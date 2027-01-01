//! The cards drawn over the picture.

use pleochroma_cut_ui_units::{
    AccessibleRole, BaselineModel, Calls, CommandModel, CrystalAxisModel, DesignBannersUnit,
    EditFiguresUnit, EditorModel, EditorTierItem, ElementHandle, LibraryModel, PleoFigure,
    PathsModel, PreferencesModel, RecentDesign, RecentDesignsModel, VerdictModel, VerdictReasonData,
    ViewportChipsUnit, ViewportModel, ViewportOverlayUnit, click, exists, find, find_id, on_ui_thread,
    pump,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

const SENTENCES: &str = " Beside each figure is its change since the Baseline: a triangle up is \
                         better, a triangle down is worse, a dash is about the same. Within the \
                         noise threshold counts as the same.";
const TITLES: [&str; 3] = ["VS BASELINE", "FIGURES", "FACE-UP"];

const NOTICE: &str = "This cut away Pavilion Main: all 16 of its facets.";
const PROBLEM: &str = "This stone leaks 67 % of its light at the pavilion.";
const NOTICE_BANNER: &str = "Facets were cut away";
const PROBLEM_BANNER: &str = "Problem with the solid";
const UNDO_LAST_HINT: &str =
    "Take back the last edit, which may be the one that caused this. Ctrl+Z does the same.";
const UNDO_HINT: &str = "Take back the edit that cut it away. Ctrl+Z does the same.";

/// The banner column over the editor's design, which has one tier, "P1".
fn banners(avail: f32) -> DesignBannersUnit {
    let ui = DesignBannersUnit::new().expect("the unit is built");
    ui.set_avail(avail);
    ui.global::<EditorModel>().set_enabled(true);
    ui.global::<ViewportModel>().set_view_owner(1);
    set_tier(&ui, "P1");
    pump(0);
    ui
}

fn set_tier(ui: &DesignBannersUnit, name: &str) {
    let tier = EditorTierItem {
        name: name.into(),
        ..EditorTierItem::default()
    };
    ui.global::<EditorModel>()
        .set_tiers(ModelRc::new(VecModel::from(vec![tier])));
}

/// Raises the vanished-facet notice about tier 0 with `words`.
fn notice(ui: &DesignBannersUnit, words: &str) {
    let verdict = ui.global::<VerdictModel>();
    verdict.set_level(0);
    verdict.set_vanish_notice_text(words.into());
    verdict.set_vanish_notice_tier(0);
    verdict.set_vanish_notice_tier_label("P1".into());
    verdict.set_vanish_notice_shown(true);
    pump(0);
}

/// Raises the problem banner with `words` about tier row `tier`.
fn problem(ui: &DesignBannersUnit, words: &str, tier: i32) {
    let verdict = ui.global::<VerdictModel>();
    let reason = VerdictReasonData {
        level: 2,
        tier,
        text: words.into(),
        ..VerdictReasonData::default()
    };
    verdict.set_reasons(ModelRc::new(VecModel::from(vec![reason])));
    verdict.set_level(2);
    pump(0);
}

/// Left, top, width and height.
fn bounds(element: &ElementHandle) -> (f32, f32, f32, f32) {
    let (at, size) = (element.absolute_position(), element.size());
    (at.x, at.y, size.width, size.height)
}

fn banner(ui: &DesignBannersUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Groupbox, label)
}

fn said(element: &ElementHandle) -> String {
    element
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

/// Fails when the start cards or the "no tiers yet" hint show for a picture that is not theirs.
#[test]
fn the_viewport_overlay_shows_the_cards_or_the_hint_never_both() {
    on_ui_thread(|| {
        let ui = ViewportOverlayUnit::new().expect("the unit is built");
        // (enabled, has_design, tiers, owner) and then (cards, hint).
        let rows = [
            ((true, false, 0, 0), (true, false)),
            ((true, false, 0, 2), (false, false)),
            ((true, true, 0, 1), (false, true)),
            ((true, true, 0, 2), (false, false)),
            ((true, true, 0, 3), (false, false)),
            ((true, true, 1, 1), (false, false)),
            ((false, false, 0, 0), (false, false)),
            ((false, true, 0, 1), (false, false)),
        ];
        for (state, shown) in rows {
            let (enabled, has_design, tiers, owner) = state;
            let editor = ui.global::<EditorModel>();
            editor.set_enabled(enabled);
            editor.set_has_design(has_design);
            editor.set_tiers(ModelRc::new(VecModel::from(vec![
                EditorTierItem::default();
                tiers
            ])));
            ui.global::<ViewportModel>().set_view_owner(owner);
            pump(0);
            let seen = (
                exists(&ui, "Open Recent"),
                exists(&ui, "New Design with No Tiers Yet"),
            );
            assert_eq!(seen, shown, "{state:?}");
        }
    });
}

#[test]
fn a_preview_from_the_window_is_named_in_the_main_picture() {
    on_ui_thread(|| {
        let ui = ViewportChipsUnit::new().expect("the unit is built");
        let paths = ui.global::<PathsModel>();
        let label = "Preview: Culet facets";
        for (popped, text, shown) in [
            (true, label, true),
            (true, "", false),
            (false, label, false),
            (false, "", false),
        ] {
            paths.set_popped_out(popped);
            paths.set_preview_label(text.into());
            pump(0);
            assert_eq!(exists(&ui, label), shown, "popped {popped}, label {text:?}");
        }

        let long = format!("Preview: {}", "M".repeat(200));
        paths.set_popped_out(true);
        paths.set_preview_label(long.as_str().into());
        pump(0);
        let chip = find(&ui, AccessibleRole::Text, &long);
        assert!(chip.size().width <= ui.get_chips_width());
    });
}

/// Both cards start below whatever height the toolbar has.
#[test]
fn the_start_cards_begin_under_the_toolbar() {
    on_ui_thread(|| {
        let ui = ViewportOverlayUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_enabled(true);
        for (toolbar, top, height) in [
            (48.0, 60.0, 640.0),
            (92.0, 104.0, 596.0),
            (136.0, 148.0, 552.0),
        ] {
            ui.set_toolbar_height(toolbar);
            pump(0);
            let (_, y, _, h) = bounds(&find_id(&ui, "EditorViewportOverlay::start-cards"));
            assert!((y - top).abs() < 0.5, "toolbar {toolbar}: top {y}");
            assert!((h - height).abs() < 0.5, "toolbar {toolbar}: height {h}");
        }

        editor.set_has_design(true);
        ui.global::<ViewportModel>().set_view_owner(1);
        for (toolbar, top) in [(48.0, 100.0), (92.0, 144.0), (136.0, 188.0)] {
            ui.set_toolbar_height(toolbar);
            pump(0);
            let (_, y, _, _) = bounds(&find_id(&ui, "EditorViewportOverlay::no-tiers"));
            assert!((y - top).abs() < 0.5, "toolbar {toolbar}: top {y}");
        }
    });
}

/// A press on a file of the start cards leaves the overlay.
#[test]
fn a_press_on_a_recent_file_leaves_the_overlay() {
    on_ui_thread(|| {
        let ui = ViewportOverlayUnit::new().expect("the unit is built");
        ui.global::<EditorModel>().set_enabled(true);
        ui.global::<RecentDesignsModel>()
            .set_shown(ModelRc::new(VecModel::from(vec![RecentDesign {
                path: "C:/a.psdd".into(),
                name: "a.psdd".into(),
                folder: SharedString::default(),
            }])));
        let opened = Calls::<SharedString>::default();
        ui.on_open_recent(opened.sink());
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "a.psdd"));
        assert_eq!(opened.take(), [SharedString::from("C:/a.psdd")]);
    });
}

/// The column reports the room it takes, and the notice waits while the problem banner shows.
#[test]
fn a_banner_takes_the_room_the_column_reports() {
    on_ui_thread(|| {
        let ui = banners(1500.0);
        let verdict = ui.global::<VerdictModel>();
        let room = |case: &str, wanted: f32, label: Option<&str>| {
            pump(0);
            assert!((ui.get_room() - wanted).abs() < 0.5, "{case}: {}", ui.get_room());
            for banner in [NOTICE_BANNER, PROBLEM_BANNER] {
                assert_eq!(exists(&ui, banner), label == Some(banner), "{case}: {banner}");
            }
        };
        room("nothing", 0.0, None);
        verdict.set_vanish_notice_text(NOTICE.into());
        verdict.set_vanish_notice_shown(true);
        room("notice", 52.0, Some(NOTICE_BANNER));
        problem(&ui, PROBLEM, 0);
        room("problem", 52.0, Some(PROBLEM_BANNER));
        verdict.set_problem_banner_hidden(true);
        room("problem hidden", 52.0, Some(NOTICE_BANNER));
        ui.global::<ViewportModel>().set_view_owner(2);
        room("another design", 0.0, None);
    });
}

/// A message that does not fit beside the buttons takes the full width, above them.
#[test]
fn both_design_banners_show_their_whole_message_in_a_narrow_view() {
    on_ui_thread(|| {
        // The test font breaks only at a line break, so the text brings one.
        for (words, label) in [(NOTICE, NOTICE_BANNER), (PROBLEM, PROBLEM_BANNER)] {
            let ui = banners(356.0);
            let long = format!("{words}\n{words}");
            if label == NOTICE_BANNER {
                notice(&ui, &long);
            } else {
                problem(&ui, &long, 0);
            }
            let message = bounds(&find_id(&ui, "DesignBanner::msg"));
            let undo = bounds(&find_id(&ui, "DesignBanner::undo"));
            let whole = banner(&ui, label);
            let (_, _, width, height) = bounds(&whole);
            assert!((message.2 - 306.0).abs() < 0.5, "{label}: {message:?}");
            assert!(message.3 > 20.0, "{label}: {message:?}");
            assert!(message.1 + message.3 <= undo.1 + 0.5, "{label}: {undo:?}");
            assert!((width - 356.0).abs() < 0.5, "{label}: {width}");
            assert!(
                (height - (8.0 + message.3 + 8.0 + 28.0 + 6.0)).abs() < 0.5,
                "{label}: {height}"
            );
            assert_eq!(said(&whole), long);
        }
        assert!(wraps_in_the_narrow_form());
    });
}

/// Whether the banner's message wraps at its words while it is not beside the buttons.
fn wraps_in_the_narrow_form() -> bool {
    const BANNER: &str = "ui/components/solid_viewport/design_banner.slint";
    pleochroma_cut_test_support::app_source::source(BANNER)
        .code()
        .contains("wrap: root.inline ? TextWrap.no-wrap : TextWrap.word-wrap")
}

#[test]
fn a_banner_is_one_row_while_everything_fits() {
    on_ui_thread(|| {
        let ui = banners(1500.0);
        notice(&ui, NOTICE);
        let width = bounds(&banner(&ui, NOTICE_BANNER)).2;
        for (avail, one_row) in [(1500.0, true), (width, true), (width - 1.0, false)] {
            ui.set_avail(avail);
            pump(0);
            let message = bounds(&find_id(&ui, "DesignBanner::msg"));
            let undo = bounds(&find_id(&ui, "DesignBanner::undo"));
            let height = bounds(&banner(&ui, NOTICE_BANNER)).3;
            if one_row {
                assert!((height - 44.0).abs() < 0.5, "{avail}: {height}");
                assert!(message.0 + message.2 <= undo.0 + 0.5, "{avail}");
            } else {
                assert!((height - (message.3 + 50.0)).abs() < 0.5, "{avail}: {height}");
                assert!(message.1 + message.3 <= undo.1 + 0.5, "{avail}");
            }
        }
    });
}

#[test]
fn each_banner_keeps_its_own_words_and_answers() {
    on_ui_thread(|| {
        let ui = banners(1500.0);
        let verdict = ui.global::<VerdictModel>();
        let problems = Calls::<()>::default();
        let sink = problems.sink();
        verdict.on_problem_banner_dismiss(move || sink(()));
        let notices = Calls::<()>::default();
        let sink = notices.sink();
        verdict.on_vanish_notice_dismiss(move || sink(()));

        problem(&ui, PROBLEM, 0);
        assert!(exists(&ui, "Undo Last Change"));
        assert_eq!(
            said(&find(&ui, AccessibleRole::Button, "Select P1")),
            "Select the tier this problem is about, in the tier table."
        );
        click(&find(&ui, AccessibleRole::Button, "Hide This Message"));
        assert_eq!((problems.take().len(), notices.take().len()), (1, 0));

        problem(&ui, PROBLEM, -1);
        assert!(!exists(&ui, "Select P1") && !exists(&ui, "Select Tier"));
        problem(&ui, PROBLEM, 5);
        assert!(exists(&ui, "Select Tier"));
        set_tier(&ui, "");
        problem(&ui, PROBLEM, 0);
        assert!(exists(&ui, "Select Tier"));

        set_tier(&ui, "P1");
        notice(&ui, NOTICE);
        assert!(exists(&ui, "Undo"));
        assert_eq!(
            said(&find(&ui, AccessibleRole::Button, "Select P1")),
            "Select this tier in the tier table."
        );
        click(&find(&ui, AccessibleRole::Button, "Dismiss"));
        assert_eq!((problems.take().len(), notices.take().len()), (0, 1));
    });
}

/// Fails when an Undo button of a banner does not ask the command table.
#[test]
fn the_banners_undo_follows_the_command() {
    on_ui_thread(|| {
        let ui = banners(1500.0);
        let answer = Rc::new(RefCell::new(SharedString::new()));
        let commands = ui.global::<CommandModel>();
        let reason = Rc::clone(&answer);
        commands.on_reason(move |id| {
            if id == "edit.undo" {
                reason.borrow().clone()
            } else {
                SharedString::new()
            }
        });
        let runs = Calls::<SharedString>::default();
        commands.on_run(runs.sink());
        let undone = Calls::<()>::default();
        let sink = undone.sink();
        ui.global::<EditorModel>().on_undo(move || sink(()));
        let ask_anew = || {
            commands.set_ready(false);
            pump(0);
            commands.set_ready(true);
            pump(0);
        };

        for (label, hint) in [("Undo Last Change", UNDO_LAST_HINT), ("Undo", UNDO_HINT)] {
            if label == "Undo" {
                notice(&ui, NOTICE);
            } else {
                problem(&ui, PROBLEM, 0);
            }
            *answer.borrow_mut() = "Locked by the guide.".into();
            ask_anew();
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(false), "{label}");
            assert_eq!(said(&button), "Locked by the guide.", "{label}");
            click(&button);
            assert!(runs.take().is_empty(), "{label}");

            *answer.borrow_mut() = SharedString::new();
            ask_anew();
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(true), "{label}");
            assert_eq!(said(&button), hint, "{label}");
            click(&button);
            assert_eq!(runs.take(), [SharedString::from("edit.undo")], "{label}");
        }
        assert!(undone.take().is_empty(), "the model is not called from Slint");
    });
}

/// The editor's figures card with `rows` figures, the first of them Brilliance.
fn edit_figures(rows: usize) -> EditFiguresUnit {
    let ui = EditFiguresUnit::new().expect("the unit is built");
    let first = PleoFigure {
        name: "Brilliance".into(),
        value: "56 %".into(),
        ..PleoFigure::default()
    };
    let mut figures = vec![PleoFigure::default(); rows];
    figures[0] = first;
    ui.global::<BaselineModel>()
        .set_card_open(ModelRc::new(VecModel::from(figures)));
    pump(0);
    ui
}

/// Gives the design the axis readout `angle` and the Doubling `doubling`.
fn set_axis(ui: &EditFiguresUnit, angle: &str, doubling: &str) {
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_axis_angle_text(angle.into());
    axis.set_doubling_text(doubling.into());
    pump(0);
}

/// Presses the button of a folded card.
fn show_figures(ui: &EditFiguresUnit) {
    pump(600);
    click(&find(ui, AccessibleRole::Button, "Show Figures"));
    pump(0);
}

#[test]
fn the_open_design_shows_its_axis_and_doubling() {
    on_ui_thread(|| {
        for narrow in [false, true] {
            let ui = edit_figures(1);
            ui.set_narrow(narrow);
            set_axis(&ui, "0\u{b0}", "3.5 arcmin");
            if narrow {
                show_figures(&ui);
            }
            for text in [
                "CRYSTAL AXIS",
                "Doubling in this view",
                "Axis 0\u{b0}",
                "Doubling 3.5 arcmin",
                "Brilliance 56 %",
            ] {
                assert!(exists(&ui, text), "narrow {narrow}: {text}");
            }
            if narrow {
                continue;
            }
            set_axis(&ui, "0\u{b0}", "");
            assert!(exists(&ui, "Axis 0\u{b0}"));
            assert!(exists(&ui, "Doubling, not measured"));
            set_axis(&ui, "", "");
            assert!(!exists(&ui, "CRYSTAL AXIS"));
            assert!(!exists(&ui, "Axis 0\u{b0}"));
            assert!(exists(&ui, "Brilliance 56 %"));
        }
    });
}

#[test]
fn the_axis_card_folds_with_the_figures_card() {
    on_ui_thread(|| {
        let ui = edit_figures(1);
        set_axis(&ui, "0\u{b0}", "3.5 arcmin");
        let folds = Calls::<bool>::default();
        ui.global::<ViewportModel>()
            .on_figures_folded_set(folds.sink());
        let copied = Calls::<SharedString>::default();
        ui.global::<LibraryModel>().on_copy_text(copied.sink());
        // The first control of a name is the figures card's, the second the axis card's.
        let nth = |label: &str, at: usize| {
            ElementHandle::find_by_accessible_label(&ui, label)
                .nth(at)
                .expect("the control")
        };

        nth("Copy the Figures", 1).invoke_accessible_default_action();
        assert_eq!(
            copied.take(),
            [SharedString::from("Axis 0\u{b0}\nDoubling 3.5 arcmin")]
        );
        set_axis(&ui, "0\u{b0}", "");
        nth("Copy the Figures", 1).invoke_accessible_default_action();
        assert_eq!(copied.take(), [SharedString::from("Axis 0\u{b0}")]);

        nth("Fold Figures", 1).invoke_accessible_default_action();
        pump(0);
        assert_eq!(folds.take(), [true]);
        assert!(!exists(&ui, "Axis 0\u{b0}"));
        assert_eq!(
            ElementHandle::find_by_accessible_label(&ui, "Show Figures").count(),
            1
        );
        show_figures(&ui);
        assert_eq!(folds.take(), [false]);
        assert!(exists(&ui, "Axis 0\u{b0}"));
        ui.global::<ViewportModel>().set_figures_folded(true);
        pump(0);
        assert!(!exists(&ui, "Axis 0\u{b0}"));
    });
}

#[test]
fn the_axis_card_never_grows_over_the_cut_slider() {
    on_ui_thread(|| {
        let ui = edit_figures(1);
        let alone = ui.get_card_height();
        for doubling in ["", "3.5 arcmin"] {
            set_axis(&ui, "0\u{b0}", doubling);
            let height = ui.get_card_height();
            assert!(
                (height - (alone + 107.0)).abs() < 0.5,
                "{doubling:?}: {height} over {alone}"
            );
        }

        ui.set_room(168.0);
        pump(0);
        assert!(exists(&ui, "Axis 0\u{b0}"));
        ui.set_room(167.0);
        pump(0);
        assert!(exists(&ui, "Show Figures"));
        assert!(!exists(&ui, "Axis 0\u{b0}"));

        for (room, shown) in [(171.0, true), (170.0, false)] {
            let ui = edit_figures(5);
            set_axis(&ui, "0\u{b0}", "3.5 arcmin");
            ui.set_room(room);
            pump(0);
            show_figures(&ui);
            assert_eq!(exists(&ui, "Axis 0\u{b0}"), shown, "room {room}");
            let height = ui.get_card_height();
            assert!(height <= room + 0.5, "room {room}: {height}");
        }
    });
}

/// Fails when the sentences about changes, the changes and the title do not share one condition,
/// in either of the two cards.
#[test]
fn the_figures_card_explains_changes_only_while_it_shows_them() {
    on_ui_thread(|| {
        let rows = [
            (false, true, SENTENCES, "VS BASELINE"),
            (false, false, "", "FIGURES"),
            (true, true, "", "FACE-UP"),
            (true, false, "", "FACE-UP"),
        ];
        for narrow in [false, true] {
            for (simple, compared, note, title) in rows {
                let ui = EditFiguresUnit::new().expect("the unit is built");
                ui.set_narrow(narrow);
                ui.global::<PreferencesModel>().set_simple_mode(simple);
                let baseline = ui.global::<BaselineModel>();
                baseline.set_card_open(ModelRc::new(VecModel::from(vec![PleoFigure::default()])));
                baseline.set_card_compared(compared);
                pump(0);
                if narrow {
                    // A narrow card starts folded, and a folded card draws no title.
                    pump(600);
                    click(&find(&ui, AccessibleRole::Button, "Show Figures"));
                }
                let case = format!("narrow {narrow}, simple {simple}, compared {compared}");
                assert_eq!(ui.get_change_note().as_str(), note, "{case}");
                for text in TITLES {
                    assert_eq!(exists(&ui, text), text == title, "{case}: {text}");
                }
            }
        }
    });
}
