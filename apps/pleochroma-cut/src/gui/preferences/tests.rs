use super::*;
use crate::{CompareWindow, RigWindow, VerdictModel, settings::model::SettingsFile};
use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::trials::SCORED_TILT_CAPTION;
use pleochroma_rules::flat;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The desktop holds no scale choices, captions or index mapping of its
/// own; `gui/preferences.rs` and `settings/model/ui_preferences.rs` take them from
/// `pleochroma_editor::preferences`. Fails when a copy, even an equal one, comes back. The
/// values themselves are checked in `every_scale_entry_chooses_its_percent`.
#[test]
fn the_desktop_defines_no_scale_choices_or_mapping_of_its_own() {
    let preferences = include_str!("../preferences.rs");
    let model = include_str!("../../settings/model/ui_preferences.rs");
    for copy in [
        "const UI_SCALE_CHOICES",
        "const AUTOMATIC_LABEL",
        "const LARGE_HANDLE_SCALE",
        "fn ui_scale_labels",
        "fn ui_scale_percent_for_index",
        "fn ui_scale_index_for_percent",
        "fn normalize_ui_scale_percent",
        "fn is_allowed_ui_scale_percent",
        "fn handle_scale",
    ] {
        assert!(!preferences.contains(copy), "preferences.rs has `{copy}`");
        assert!(!model.contains(copy), "ui_preferences.rs has `{copy}`");
    }
}

/// What no component may write, Rust still sets and reads.
#[test]
fn rust_may_set_and_read_an_in_property() {
    on_ui_thread(|| {
        use crate::{SweepModel, TiltModel, TiltVideoExportModel, UpdateModel};
        use slint::Model as _;

        let ui = MainWindow::new().expect("the main window builds");
        let update = ui.global::<UpdateModel>();
        update.set_consent_pending(true);
        update.set_status_text("x".into());
        assert!(update.get_consent_pending());
        assert_eq!(update.get_status_text(), "x");

        let sweep = ui.global::<SweepModel>();
        sweep.set_dialog_open(true);
        assert!(sweep.get_dialog_open());

        let tilt = ui.global::<TiltModel>();
        tilt.set_hover_tilt(12.5);
        assert!((tilt.get_hover_tilt() - 12.5).abs() < f32::EPSILON);

        let video = ui.global::<TiltVideoExportModel>();
        video.set_video_axes(ModelRc::new(VecModel::from(vec![2, 0])));
        assert_eq!(video.get_video_axes().iter().collect::<Vec<_>>(), [2, 0]);
    });
}

#[test]
fn every_scale_entry_chooses_its_percent() {
    let cases: [(i32, u16); 11] = [
        (0, 0),
        (1, 75),
        (2, 90),
        (3, 100),
        (4, 110),
        (5, 125),
        (6, 150),
        (7, 175),
        (8, 200),
        (-1, 0),
        (9, 0),
    ];
    for (index, percent) in cases {
        assert_eq!(ui_scale_percent_for_index(index), percent, "entry {index}");
    }
}

/// The handler of the scale combo stores the percent of the picked entry.
#[test]
fn a_picked_scale_is_stored() {
    on_ui_thread(|| {
        let (persister, path) = install_scratch_persister("scale");
        let ui = MainWindow::new().expect("the main window builds");
        setup_preferences_callbacks(&ui, &persister);
        let prefs = ui.global::<PreferencesModel>();
        prefs.invoke_ui_scale_changed(5);
        assert_eq!(persister.snapshot().settings.ui_scale_percent, 125);
        prefs.invoke_ui_scale_changed(9);
        assert_eq!(persister.snapshot().settings.ui_scale_percent, 0);
        let _ = std::fs::remove_dir_all(path.parent().expect("a parent directory"));
    });
}

#[test]
fn the_environment_override_follows_the_saved_scale() {
    assert_eq!(scale_factor_override(125, false).as_deref(), Some("1.25"));
    assert_eq!(scale_factor_override(75, false).as_deref(), Some("0.75"));
    assert_eq!(scale_factor_override(200, false).as_deref(), Some("2"));
    assert_eq!(scale_factor_override(0, false), None, "Automatic");
    assert_eq!(scale_factor_override(133, false), None, "not offered");
}

#[test]
fn a_scale_the_user_set_in_the_environment_wins_over_the_saved_one() {
    assert_eq!(scale_factor_override(125, true), None);
    assert_eq!(scale_factor_override(0, true), None);
}

#[test]
fn the_range_combo_lists_the_six_choices_in_order_and_ninety_is_last() {
    let labels = tilt_range_labels();
    assert_eq!(
        labels,
        [
            "\u{b1}15\u{b0}",
            "\u{b1}20\u{b0}",
            "\u{b1}30\u{b0}",
            "\u{b1}45\u{b0}",
            "\u{b1}60\u{b0}",
            "\u{b1}90\u{b0} (all tilts)",
        ]
    );
}

#[test]
fn the_harness_names_the_tilt_ranges_the_app_offers() {
    let labels = tilt_range_labels();
    for (degrees, expected) in [(30, "\u{b1}30\u{b0}"), (90, "\u{b1}90\u{b0} (all tilts)")] {
        let entry = usize::try_from(tilt_range_index_for(degrees)).unwrap_or_default();
        assert_eq!(
            labels.get(entry).map(String::as_str),
            Some(expected),
            "{degrees}"
        );
    }
}

#[test]
fn every_range_entry_maps_to_a_range_and_back_and_odd_ones_mean_ninety() {
    for (position, &degrees) in DISPLAY_TILT_WINDOW_CHOICES_DEG.iter().enumerate() {
        let index = i32::try_from(position).expect("a small index");
        assert_eq!(tilt_range_for_index(index), degrees);
        assert_eq!(tilt_range_index_for(degrees), index);
    }
    assert_eq!(tilt_range_index_for(90), 5, "the default is the last entry");
    assert_eq!(tilt_range_for_index(-1), 90);
    assert_eq!(tilt_range_for_index(6), 90);
    assert_eq!(tilt_range_index_for(25), 5);
}

#[test]
fn a_range_sink_is_told_every_change_and_forgotten_once_its_window_is_gone() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let alive = Rc::new(Cell::new(true));
    let (sink_seen, sink_alive) = (Rc::clone(&seen), Rc::clone(&alive));
    register_tilt_range_sink(move |degrees| {
        sink_seen.borrow_mut().push(degrees);
        sink_alive.get()
    });
    assert_eq!(
        seen.borrow().len(),
        1,
        "told the range in force on registering"
    );
    sinks::notify(&TILT_RANGE_SINKS, 30);
    sinks::notify(&TILT_RANGE_SINKS, 60);
    assert_eq!(seen.borrow()[1..], [30, 60]);
    alive.set(false);
    sinks::notify(&TILT_RANGE_SINKS, 45);
    sinks::notify(&TILT_RANGE_SINKS, 90);
    assert_eq!(
        seen.borrow().len(),
        4,
        "the closed window's sink answered once, then left"
    );
}

/// A tilt range sink is called once while it registers; one that says its window is gone is
/// not kept.
#[test]
fn a_tilt_range_sink_is_called_once_while_it_registers() {
    let kept = Rc::new(RefCell::new(Vec::new()));
    let gone = Rc::new(RefCell::new(Vec::new()));
    let (kept_seen, gone_seen) = (Rc::clone(&kept), Rc::clone(&gone));
    register_tilt_range_sink(move |degrees| {
        kept_seen.borrow_mut().push(degrees);
        true
    });
    register_tilt_range_sink(move |degrees| {
        gone_seen.borrow_mut().push(degrees);
        false
    });
    assert_eq!(*kept.borrow(), [display_tilt_window_deg()]);
    assert_eq!(*gone.borrow(), [display_tilt_window_deg()]);
    sinks::notify(&TILT_RANGE_SINKS, 45);
    assert_eq!(kept.borrow().len(), 2);
    assert_eq!(gone.borrow().len(), 1);
}

#[test]
fn the_scored_range_is_the_one_the_engine_traces() {
    let largest = TILT_ANGLES_DEG.iter().copied().fold(0.0_f32, f32::max);
    let words = scored_tilt_words();
    assert_eq!(words, "\u{b1}90\u{b0}");
    assert_eq!(words, format!("\u{b1}{largest:.0}\u{b0}"));
    assert!(SCORED_TILT_CAPTION.contains(&words), "{SCORED_TILT_CAPTION}");
}

#[test]
fn the_scored_range_does_not_follow_the_preference() {
    on_ui_thread(|| {
        let ui = CompareWindow::new().expect("the compare window builds");
        let words = ui.global::<TiltWindows>();
        assert_eq!(words.get_displayed(), "");
        assert_eq!(words.get_displayed_plain(), "");
        assert_eq!(words.get_scored(), "");

        for degrees in [30, 90] {
            set_tilt_words(&words, degrees);
            assert_eq!(
                words.get_displayed().as_str(),
                display_tilt_window_caption(degrees)
            );
            assert_eq!(
                words.get_displayed_plain().as_str(),
                display_tilt_window_plain(degrees)
            );
            assert_eq!(words.get_scored(), "\u{b1}90\u{b0}");
        }
    });
}

#[test]
fn the_main_window_has_its_words_before_it_is_shown() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window builds");
        bind_main_window_tilt_words(&ui);
        assert_eq!(ui.global::<TiltWindows>().get_scored(), "\u{b1}90\u{b0}");
    });
}

/// A sink that records every state it is given and stays registered while `alive`.
fn recording_sink(
    seen: &Rc<RefCell<Vec<bool>>>,
    alive: &Rc<Cell<bool>>,
) -> impl Fn(bool) -> bool + 'static {
    let seen = Rc::clone(seen);
    let alive = Rc::clone(alive);
    move |on| {
        seen.borrow_mut().push(on);
        alive.get()
    }
}

#[test]
fn a_new_window_starts_in_the_current_palette_and_follows_later_changes() {
    apply_high_contrast(true);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let alive = Rc::new(Cell::new(true));
    register_theme_sink(recording_sink(&seen, &alive));
    assert_eq!(*seen.borrow(), vec![true], "starts in the current state");

    apply_high_contrast(false);
    apply_high_contrast(true);
    assert_eq!(*seen.borrow(), vec![true, false, true]);
    assert!(high_contrast_enabled());
    apply_high_contrast(false);
}

#[test]
fn every_registered_window_switches_together() {
    apply_high_contrast(false);
    let first = Rc::new(RefCell::new(Vec::new()));
    let second = Rc::new(RefCell::new(Vec::new()));
    let alive = Rc::new(Cell::new(true));
    register_theme_sink(recording_sink(&first, &alive));
    register_theme_sink(recording_sink(&second, &alive));
    apply_high_contrast(true);
    assert_eq!(*first.borrow(), vec![false, true]);
    assert_eq!(*second.borrow(), vec![false, true]);
    apply_high_contrast(false);
}

#[test]
fn a_closed_window_is_forgotten_and_never_called_again() {
    apply_high_contrast(false);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let alive = Rc::new(Cell::new(true));
    register_theme_sink(recording_sink(&seen, &alive));
    alive.set(false);
    apply_high_contrast(true); // reported gone: dropped here
    apply_high_contrast(false);
    assert_eq!(*seen.borrow(), vec![false, true]);

    // A sink that is already gone when it registers is never kept at all.
    let gone = Rc::new(RefCell::new(Vec::new()));
    register_theme_sink(recording_sink(&gone, &alive));
    apply_high_contrast(true);
    assert_eq!(*gone.borrow(), vec![false]);
    apply_high_contrast(false);
}

#[test]
fn a_sink_may_register_another_while_it_is_told() {
    apply_high_contrast(false);
    let first = Rc::new(RefCell::new(Vec::new()));
    let second = Rc::new(RefCell::new(Vec::new()));
    let alive = Rc::new(Cell::new(true));
    let outer = recording_sink(&first, &alive);
    let (inner_seen, inner_alive) = (Rc::clone(&second), Rc::clone(&alive));
    let once = Cell::new(false);
    register_theme_sink(move |on| {
        if on && !once.replace(true) {
            register_theme_sink(recording_sink(&inner_seen, &inner_alive));
        }
        outer(on)
    });
    apply_high_contrast(true);
    apply_high_contrast(false);
    assert_eq!(*first.borrow(), vec![false, true, false]);
    assert_eq!(*second.borrow(), vec![true, false]);

    let first = Rc::new(RefCell::new(Vec::new()));
    let second = Rc::new(RefCell::new(Vec::new()));
    let (outer_seen, inner_seen) = (Rc::clone(&first), Rc::clone(&second));
    let mut registered = false;
    register_tilt_range_sink(move |degrees| {
        if degrees == 30 && !registered {
            registered = true;
            let inner_seen = Rc::clone(&inner_seen);
            register_tilt_range_sink(move |degrees| {
                inner_seen.borrow_mut().push(degrees);
                true
            });
        }
        outer_seen.borrow_mut().push(degrees);
        true
    });
    sinks::notify(&TILT_RANGE_SINKS, 30);
    sinks::notify(&TILT_RANGE_SINKS, 60);
    assert_eq!(*first.borrow(), vec![90, 30, 60]);
    assert_eq!(*second.borrow(), vec![90, 60]);
}

#[test]
fn sinks_are_told_in_the_order_they_came() {
    apply_high_contrast(false);
    let told = Rc::new(RefCell::new(Vec::new()));
    let register = |name: &'static str| {
        let told = Rc::clone(&told);
        move |_on: bool| {
            told.borrow_mut().push(name);
            true
        }
    };
    let (first, late) = (register("a"), register("d"));
    let late = Cell::new(Some(late));
    register_theme_sink(move |on| {
        if on && let Some(late) = late.take() {
            register_theme_sink(late);
        }
        first(on)
    });
    let second = register("b");
    register_theme_sink(move |on| second(on) && !on);
    register_theme_sink(register("c"));
    apply_high_contrast(true);
    told.borrow_mut().clear();
    apply_high_contrast(false);
    assert_eq!(*told.borrow(), vec!["a", "c", "d"]);
}

#[test]
fn a_bound_window_follows_high_contrast() {
    on_ui_thread(|| {
        apply_high_contrast(true);
        let compare = CompareWindow::new().expect("the compare window builds");
        let rig = RigWindow::new().expect("the rig window builds");
        bind_window_theme(&compare);
        bind_window_theme(&rig);
        assert!(compare.global::<Theme>().get_high_contrast());
        assert!(rig.global::<Theme>().get_high_contrast());

        apply_high_contrast(false);
        assert!(!compare.global::<Theme>().get_high_contrast());
        assert!(!rig.global::<Theme>().get_high_contrast());

        drop(rig);
        apply_high_contrast(true);
        assert!(compare.global::<Theme>().get_high_contrast());
        apply_high_contrast(false);
    });
}

/// The note color is worked out from the window's own theme, high contrast included.
#[test]
fn the_note_color_follows_high_contrast() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window builds");
        let theme = ui.global::<Theme>();
        let [plain, strong] = [false, true].map(|high_contrast| {
            theme.set_high_contrast(high_contrast);
            pleochroma_cut_ui_units::pump(0);
            let note = ui.global::<VerdictModel>().get_note_color();
            assert_eq!(note, theme.get_accent_cyan(), "{high_contrast}");
            note
        });
        assert_ne!(plain, strong);
    });
}

/// A persister on a scratch path, installed for this test's thread.
pub(super) fn install_scratch_persister(
    tag: &str,
) -> (Arc<SettingsPersister>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "pleochroma-cut-preferences-test-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    let path = dir.join("settings.toml");
    let persister = Arc::new(SettingsPersister::spawn(
        path.clone(),
        SettingsFile::default(),
    ));
    SettingsPersister::install_for_this_thread(&persister);
    (persister, path)
}

#[test]
fn the_snap_pill_is_saved_through_the_ambient_persister() {
    let (persister, path) = install_scratch_persister("snap");
    assert!(!persister.snapshot().settings.tool_flags.manipulate_snap_off);
    persist_snap_off(true);
    assert!(persister.snapshot().settings.tool_flags.manipulate_snap_off);
    persist_snap_off(false);
    assert!(!persister.snapshot().settings.tool_flags.manipulate_snap_off);

    persist_snap_off(true);
    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("manipulate_snap_off = true"), "{text}");
    let _ = std::fs::remove_dir_all(path.parent().expect("a parent directory"));
}

#[test]
fn the_symmetric_pill_is_saved_and_the_slice_mode_never_is() {
    let (persister, path) = install_scratch_persister("symmetric");
    assert!(persister.snapshot().settings.tool_flags.slice_symmetric);
    persist_slice_symmetric(false);
    assert!(!persister.snapshot().settings.tool_flags.slice_symmetric);

    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("slice_symmetric = false"), "{text}");
    assert!(
        !text.contains("slice_mode"),
        "the Slice tool must not be remembered: {text}"
    );
    let _ = std::fs::remove_dir_all(path.parent().expect("a parent directory"));
}

#[test]
fn the_crystal_axis_toggle_is_off_by_default_and_remembered_once_chosen() {
    let (persister, path) = install_scratch_persister("crystal-axis");
    assert!(
        !persister.snapshot().settings.tool_flags.show_crystal_axis,
        "off by default"
    );
    persist_show_crystal_axis(true);
    assert!(persister.snapshot().settings.tool_flags.show_crystal_axis);

    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("show_crystal_axis = true"), "{text}");
    let _ = std::fs::remove_dir_all(path.parent().expect("a parent directory"));
}

#[test]
fn a_settings_file_without_the_crystal_axis_key_loads_it_off() {
    let file: SettingsFile = toml::from_str("[settings]\nlarge_handles = true\n")
        .expect("an older settings file parses");
    assert!(!file.settings.tool_flags.show_crystal_axis);
    assert!(file.settings.ui_flags.large_handles);
}

#[test]
fn the_adaptive_viewport_switch_is_off_by_default_saved_and_applied() {
    let (persister, path) = install_scratch_persister("adaptive-viewport");
    let ctx = Mutex::new(RenderContext::default());
    assert!(
        !persister
            .snapshot()
            .settings
            .viewport_flags
            .adaptive_viewport
    );
    assert!(!RenderContext::lock(&ctx).options.adaptive_viewport);

    RenderContext::lock(&ctx).dirty = false;
    apply_adaptive_viewport(&ctx, &persister, true);
    assert!(
        persister
            .snapshot()
            .settings
            .viewport_flags
            .adaptive_viewport
    );
    let guard = RenderContext::lock(&ctx);
    let (applied, dirty) = (guard.options.adaptive_viewport, guard.dirty);
    drop(guard);
    assert!(applied);
    assert!(dirty, "a real change restarts the picture");

    // Setting it to what it already is restarts nothing.
    RenderContext::lock(&ctx).dirty = false;
    apply_adaptive_viewport(&ctx, &persister, true);
    assert!(!RenderContext::lock(&ctx).dirty);

    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("adaptive_viewport = true"), "{text}");

    apply_adaptive_viewport(&ctx, &persister, false);
    assert!(
        !persister
            .snapshot()
            .settings
            .viewport_flags
            .adaptive_viewport
    );
    assert!(!RenderContext::lock(&ctx).options.adaptive_viewport);
    let _ = std::fs::remove_dir_all(path.parent().expect("a parent directory"));
}

#[test]
fn a_settings_file_without_the_adaptive_viewport_key_loads_it_off() {
    let file: SettingsFile = toml::from_str("[settings]\nlarge_handles = true\n")
        .expect("an older settings file parses");
    assert!(!file.settings.viewport_flags.adaptive_viewport);
    let on: SettingsFile = toml::from_str("[settings]\nadaptive_viewport = true\n")
        .expect("a file with the key parses");
    assert!(on.settings.viewport_flags.adaptive_viewport);
}

/// The line under "Show the Welcome Tour Again" names the moment its hint names.
#[test]
fn the_tour_feedback_names_the_same_moment() {
    assert_eq!(
        super::TOUR_FEEDBACK,
        "The welcome dialog opens when you close Preferences."
    );
    let code = flat(&source("src/gui/preferences.rs").code());
    assert!(
        code.contains("acknowledge_saved(&ui_weak, &store, TOUR_FEEDBACK)"),
        "{code}"
    );
}

#[test]
fn saving_a_pill_without_a_persister_does_nothing() {
    // No persister is installed on this test's own thread.
    persist_snap_off(true);
    persist_slice_symmetric(false);
    persist_show_crystal_axis(true);
}
