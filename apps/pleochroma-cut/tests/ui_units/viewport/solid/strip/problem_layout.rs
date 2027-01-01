//! Warning and figures layout in the short Design viewport.

use super::{
    AccessibleRole, Calls, EditorModel, OpticalModel, SolidPreviewModel, SolidViewportUnit,
    ViewportModel, click, control_rect, diagnosed, edges, exists, exists_id, find, find_id,
    holds_focus, keys, neutral_map_caption, on_ui_thread, panel_edges, pump, reveal_diagnostics,
    settle, step_focus, toggle_neutral_map,
};
use pleochroma_cut_ui_units::{
    BaselineModel, CommandModel, ManipulateModel, PleoFigure, VerdictModel, VerdictReasonData,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, SharedString, VecModel,
    platform::{PointerEventButton, WindowEvent},
};

const WARNING: &str = "About 92 % of the face reads dark (extinction): 90 % shows the viewer's \
    own shadow, 2 % reads dark for other reasons.";
const WARNING_GROUP: &str = "Problem with the solid";
const WARNING_SLOT: &str = "DesignOverlays::banners";
const WARNING_KEYS: &str = "DesignBanners::scroll-keys";
const FIGURES_CARD: &str = "DesignOverlays::edit-figures";
const NO_TIERS: &str = "EditorViewportOverlay::no-tiers";

pub(super) fn set_problem(ui: &SolidViewportUnit, words: &str) {
    ui.global::<EditorModel>().set_enabled(true);
    let verdict = ui.global::<VerdictModel>();
    verdict.set_reasons(ModelRc::new(VecModel::from(vec![VerdictReasonData {
        text: words.into(),
        level: 2,
        tier: -1,
        ..VerdictReasonData::default()
    }])));
    verdict.set_level(2);
    settle();
}

fn assert_warning_geometry(ui: &SolidViewportUnit, compact: bool) {
    let banner = find(ui, AccessibleRole::Groupbox, WARNING_GROUP);
    assert_eq!(banner.accessible_description().as_deref(), Some(WARNING));
    let (left, top, width, height) = control_rect(&banner);
    let (pill_top, _) = edges(ui, "SolidViewportToolbar::status-pill").expect("the status pill");
    assert!(
        top + height <= pill_top,
        "the warning overlaps the status pill"
    );
    let (msg_x, msg_y, msg_w, msg_h) = control_rect(&find_id(ui, "DesignBanner::msg"));
    assert!(msg_w > 0.0 && msg_h > 0.0);
    assert!(msg_x >= left && msg_y >= top && msg_y + msg_h <= top + height + 0.5);

    let action = |label| control_rect(&find(ui, AccessibleRole::Button, label));
    let undo = action("Undo Last Change");
    let hide = action("Hide This Message");
    for (x, y, w, h) in [undo, hide] {
        assert!(w > 0.0 && h > 0.0);
        assert!(x >= left && x + w <= left + width + 0.5);
        assert!(y >= top && y + h <= top + height + 0.5);
    }
    assert!(undo.0 + undo.2 <= hide.0 + 0.5, "warning actions overlap");
    if compact {
        assert!(
            msg_x + msg_w <= undo.0 + 0.5,
            "compact actions sit beside the words"
        );
        assert!(msg_y < undo.1 + undo.3 && undo.1 < msg_y + msg_h);
    } else {
        assert!(
            msg_y + msg_h <= undo.1 + 0.5,
            "with room, the actions stay below the words"
        );
    }
}

fn assert_figures_fit(ui: &SolidViewportUnit, shown: bool) {
    let figures = edges(ui, FIGURES_CARD);
    assert_eq!(figures.is_some(), shown);
    if let Some((top, bottom)) = figures {
        let (pill_top, _) =
            edges(ui, "SolidViewportToolbar::status-pill").expect("the status pill");
        if let Some((_, warning_bottom)) = edges(ui, WARNING_SLOT) {
            assert!(top >= warning_bottom, "figures overlap the warning");
        }
        assert!(
            top < bottom && bottom + 4.0 <= pill_top + 0.5,
            "figures overlap the bottom controls"
        );
    }
}

fn exercise_pause_in_the_short_view(ui: &SolidViewportUnit) {
    let viewport = ui.global::<ViewportModel>();
    assert_eq!(ui.global::<EditorModel>().get_tiers().row_count(), 0);
    assert!(
        !exists_id(ui, NO_TIERS),
        "the empty-tier callout must clear the status row"
    );
    assert!(!viewport.get_render_paused());
    let toggles = Calls::<bool>::default();
    viewport.on_pause_toggled(toggles.sink());
    for (label, paused) in [("Live", true), ("Paused", false)] {
        let button = find(ui, AccessibleRole::Button, label);
        assert_eq!(button.accessible_enabled(), Some(true));
        let (x, y, width, height) = control_rect(&button);
        let pill = find_id(ui, "SolidViewportToolbar::status-pill");
        let (left, top, pill_width, pill_height) = control_rect(&pill);
        let (_, warning_bottom) = edges(ui, WARNING_SLOT).expect("the warning slot");
        assert!(width > 0.0 && height > 0.0);
        assert!(x >= left && x + width <= left + pill_width);
        assert!(y >= warning_bottom && y >= top && y + height <= top + pill_height);
        assert!(x + width <= ui.get_view_w() && y + height <= ui.get_view_h());

        button.mock_single_click(PointerEventButton::Left);
        assert_eq!(
            viewport.get_render_paused(),
            paused,
            "clicking {label} must change the live render"
        );
        assert_eq!(
            toggles.take(),
            [paused],
            "one pause callback per pointer click"
        );
        settle();
    }
}

fn callout_above_status(ui: &SolidViewportUnit) -> (f32, f32) {
    let callout = edges(ui, NO_TIERS).expect("the empty-tier callout fits");
    let (_, warning_bottom) = edges(ui, WARNING_SLOT).expect("the warning slot");
    let (_, figures_bottom) = edges(ui, FIGURES_CARD).expect("the visible figures");
    let (pill_top, _) = edges(ui, "SolidViewportToolbar::status-pill").expect("the status pill");
    assert!(
        warning_bottom <= callout.0,
        "the zero-tier callout overlaps the warning"
    );
    assert!(
        figures_bottom <= callout.0,
        "the zero-tier callout overlaps the figures"
    );
    assert!(
        callout.1 <= pill_top,
        "the zero-tier callout overlaps the status row"
    );
    callout
}

fn exercise_callout_with_figures_and_hint(ui: &SolidViewportUnit) {
    const HINT: &str = "Drag its handles to adjust";
    ui.set_view_h(460.0);
    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_hint_text(HINT.into());
    let figure = PleoFigure {
        name: "Brilliance".into(),
        value: "56 %".into(),
        ..PleoFigure::default()
    };
    let baseline = ui.global::<BaselineModel>();
    baseline.set_card_open(ModelRc::new(VecModel::from(vec![figure; 12])));
    settle();

    let (callout_top, _) = callout_above_status(ui);
    let (_, hint_top, _, hint_height) = control_rect(&find(ui, AccessibleRole::Text, HINT));
    assert!(
        hint_top + hint_height <= callout_top,
        "the zero-tier callout overlaps the manipulation hint"
    );

    click(&find(ui, AccessibleRole::Button, "Show Figures"));
    settle();
    assert_figures_fit(ui, true);
    assert!(
        !exists_id(ui, NO_TIERS),
        "the expanded figures need the callout's room"
    );
    click(&find(ui, AccessibleRole::Button, "Fold Figures"));
    settle();
    callout_above_status(ui);
    manipulate.set_hint_text(SharedString::default());
}

fn exercise_short_problem_layout(ui: &SolidViewportUnit) {
    let verdict = ui.global::<VerdictModel>();
    let commands = ui.global::<CommandModel>();
    let runs = Calls::<SharedString>::default();
    commands.on_run(runs.sink());
    commands.set_ready(true);

    click(&find(ui, AccessibleRole::Button, "Undo Last Change"));
    assert_eq!(runs.take(), [SharedString::from("edit.undo")]);
    exercise_pause_in_the_short_view(ui);

    let weak = ui.as_weak();
    verdict.on_problem_banner_dismiss(move || {
        weak.unwrap()
            .global::<VerdictModel>()
            .set_problem_banner_hidden(true);
    });
    click(&find(ui, AccessibleRole::Button, "Hide This Message"));
    settle();
    assert!(!exists(ui, WARNING_GROUP));
    assert_figures_fit(ui, true);

    let preview = ui.global::<SolidPreviewModel>();
    let framed_top = preview.get_frame_top_cover();
    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_hint_text("Drag its handles to adjust".into());
    settle();
    assert_figures_fit(ui, false);
    assert!((preview.get_frame_top_cover() - framed_top).abs() < 0.5);
    manipulate.set_hint_text(SharedString::default());
    settle();
    assert_figures_fit(ui, true);
    assert!((preview.get_frame_top_cover() - framed_top).abs() < 0.5);

    ui.set_view_h(231.0);
    settle();
    assert_figures_fit(ui, false);

    ui.set_view_h(240.0);
    verdict.set_problem_banner_hidden(false);
    settle();
    assert_warning_geometry(ui, true);
    assert_figures_fit(ui, false);

    ui.set_view_h(380.0);
    settle();
    assert_warning_geometry(ui, false);
    assert_figures_fit(ui, true);
    callout_above_status(ui);
    exercise_callout_with_figures_and_hint(ui);

    ui.set_view_h(240.0);
    settle();
    assert_warning_geometry(ui, true);
    assert_figures_fit(ui, false);
}

#[test]
fn a_problem_leaves_the_narrow_diagnostics_beside_the_toolbar() {
    on_ui_thread(|| {
        // The size of the picture within the short Design place, below the window headers.
        let ui = diagnosed(1, 560.0);
        ui.set_view_h(240.0);
        let optical = ui.global::<OpticalModel>();
        optical.set_pattern_sensed(true);
        optical.set_panel_open(false);
        set_problem(&ui, WARNING);

        let show = || find(&ui, AccessibleRole::Button, "Show Overlays");
        let diagnostics = || find(&ui, AccessibleRole::Button, "Optical Diagnostics");
        let warning = || find(&ui, AccessibleRole::Groupbox, "Problem with the solid");
        let warning_position = warning().absolute_position();
        let show_position = show().absolute_position();
        click(&diagnostics());
        settle();
        assert!(
            optical.get_panel_open(),
            "the Diagnostics button must open its panel"
        );
        let preview = ui.global::<SolidPreviewModel>();
        let pill = edges(&ui, "SolidViewportToolbar::status-pill");
        assert!(
            exists(&ui, "Optical Diagnostics Panel"),
            "no panel at {}x{}; frame covers {} and {}; warning {:?}, Show {:?}, Diagnostics {:?}, status {pill:?}, panel {:?}",
            preview.get_viewport_width(),
            preview.get_viewport_height(),
            preview.get_frame_top_cover(),
            preview.get_frame_bottom_cover(),
            control_rect(&warning()),
            control_rect(&show()),
            control_rect(&diagnostics()),
            panel_edges(&ui),
        );
        let panel = find(&ui, AccessibleRole::Groupbox, "Optical Diagnostics Panel");
        let at = panel.absolute_position();
        let bottom = at.y + panel.size().height;
        let (pill_top, _) = pill.expect("the status pill");
        assert!(bottom <= warning_position.y && bottom <= pill_top);
        for button in [show(), diagnostics()] {
            assert!(button.absolute_position().x + button.size().width <= at.x);
        }
        assert_warning_geometry(&ui, true);
        assert_figures_fit(&ui, false);

        click(&show());
        settle();
        assert!(exists(&ui, "Surface Finish"), "Show still opens its menu");
        keys(&ui, "Escape");
        settle();
        assert!(!exists(&ui, "Surface Finish"));

        for (role, label) in [
            (AccessibleRole::Checkbox, "Fire (Dispersion Potential)"),
            (AccessibleRole::Checkbox, "Static when rocked layer"),
            (AccessibleRole::Checkbox, "Viewer's reflection layer"),
            (AccessibleRole::Slider, "Optical diagnostic opacity"),
        ] {
            let item = reveal_diagnostics(&ui, role, label);
            if role == AccessibleRole::Checkbox {
                click(&item);
            } else {
                assert!(
                    item.size().width > item.size().height,
                    "the slider has travel"
                );
            }
        }
        assert!(optical.get_fire());
        assert!(optical.get_static_when_rocked());
        assert!(optical.get_viewer_reflection());
        optical.set_opacity(0.9);
        let reset = reveal_diagnostics(&ui, AccessibleRole::Button, "Reset to 45%");
        click(&reset);
        assert!((optical.get_opacity() - 0.45).abs() < f32::EPSILON);
        let refreshes = Calls::<()>::default();
        let sink = refreshes.sink();
        optical.on_refresh(move || sink(()));
        let refresh = reveal_diagnostics(&ui, AccessibleRole::Button, "Refresh Diagnostic Map");
        click(&refresh);
        assert_eq!(refreshes.take(), [()]);

        toggle_neutral_map(&optical, &neutral_map_caption(&ui));
        assert!(optical.get_map_mode());
        click(&diagnostics());
        settle();
        assert!(panel_edges(&ui).is_none());
        assert_eq!(show().absolute_position(), show_position);
        assert_eq!(warning().absolute_position(), warning_position);
        exercise_short_problem_layout(&ui);
    });
}

#[test]
fn an_editor_figures_card_keeps_its_fold_choice_when_space_runs_out() {
    let fold_scope = "PleoFigures::fold-fs";
    on_ui_thread(move || {
        let ui = diagnosed(1, 560.0);
        ui.global::<OpticalModel>().set_panel_open(false);
        let baseline = ui.global::<BaselineModel>();
        let figure = PleoFigure {
            name: "Brilliance".into(),
            value: "56 %".into(),
            ..PleoFigure::default()
        };
        baseline.set_card_open(ModelRc::new(VecModel::from(vec![figure.clone(); 6])));
        baseline.set_card_folded(ModelRc::new(VecModel::from(vec![figure])));
        let viewport = ui.global::<ViewportModel>();
        viewport.set_figures_folded(true);
        let folds = Calls::<bool>::default();
        let sink = folds.sink();
        let weak = ui.as_weak();
        viewport.on_figures_folded_set(move |folded| {
            sink(folded);
            weak.unwrap()
                .global::<ViewportModel>()
                .set_figures_folded(folded);
        });

        let show = || find(&ui, AccessibleRole::Button, "Show Figures");
        ui.set_view_h(259.0);
        settle();
        assert_figures_fit(&ui, true);
        assert_eq!(show().accessible_enabled(), Some(false));
        assert_eq!(
            show().accessible_description().as_deref(),
            Some("Make the design viewport taller to open the figures.")
        );
        click(&show());
        show().invoke_accessible_default_action();
        assert!(
            !(0..64).any(|_| {
                step_focus(&ui, true);
                holds_focus(&ui, fold_scope)
            }),
            "Tab skips the disabled Show Figures button"
        );
        assert_eq!(folds.take(), [] as [bool; 0]);
        assert!(viewport.get_figures_folded());

        ui.set_view_h(260.0);
        settle();
        assert_eq!(show().accessible_enabled(), Some(true));
        assert!(
            (0..64).any(|_| {
                step_focus(&ui, true);
                holds_focus(&ui, fold_scope)
            }),
            "Tab reaches Show Figures when its header and a row fit"
        );
        keys(&ui, "Return");
        settle();
        assert_eq!(folds.take(), [false]);
        assert_figures_fit(&ui, true);
        assert!(exists(&ui, "Fold Figures"));

        ui.set_view_h(240.0);
        settle();
        keys(&ui, "Return");
        assert_figures_fit(&ui, true);
        assert_eq!(show().accessible_enabled(), Some(false));
        assert!(!viewport.get_figures_folded());
        assert_eq!(folds.take(), [] as [bool; 0]);

        ui.set_view_h(231.0);
        settle();
        assert_figures_fit(&ui, false);
        ui.set_view_h(260.0);
        settle();
        assert_figures_fit(&ui, true);
        assert!(
            exists(&ui, "Fold Figures"),
            "the previous open card returns"
        );
        assert_eq!(folds.take(), [] as [bool; 0]);
    });
}

fn set_overflowing_warnings(ui: &SolidViewportUnit) -> String {
    ui.set_view_h(240.0);
    ui.global::<OpticalModel>().set_panel_open(false);
    let words = [
        "The first warning line.",
        "The second warning line.",
        "The third warning line.",
        "The fourth warning line.",
        "The fifth warning line.",
        "The sixth warning line.",
        "The seventh warning line.",
        "The last line before the actions.",
    ]
    .join("\n");
    set_problem(ui, &words);
    let verdict = ui.global::<VerdictModel>();
    let viewport = ui.global::<ViewportModel>();
    let weak = ui.as_weak();
    verdict.on_problem_banner_dismiss(move || {
        weak.unwrap()
            .global::<VerdictModel>()
            .set_problem_banner_hidden(true);
    });
    viewport.set_gpu_status_text("The trace renderer changed.".into());
    settle();
    words
}

#[test]
fn an_overflowing_warning_scrolls_by_key_and_wheel_then_restores_its_top() {
    on_ui_thread(|| {
        let ui = diagnosed(1, 560.0);
        let words = set_overflowing_warnings(&ui);
        let verdict = ui.global::<VerdictModel>();
        let column = || find_id(&ui, "DesignBanners::column").absolute_position().y;
        let actions_in_slot = || {
            let (top, bottom) = edges(&ui, WARNING_SLOT).expect("the banner slot");
            edges(&ui, "DesignBanner::hide").is_some_and(|(y, end)| top <= y && end <= bottom + 0.5)
        };
        let original_top = column();
        assert!(
            !actions_in_slot(),
            "the short slot starts at the beginning of the warning"
        );
        assert_eq!(
            find(&ui, AccessibleRole::Groupbox, WARNING_GROUP)
                .accessible_description()
                .as_deref(),
            Some(words.as_str())
        );

        let focus_warnings = || {
            (0..64).any(|_| {
                step_focus(&ui, true);
                holds_focus(&ui, WARNING_KEYS)
            })
        };
        assert!(focus_warnings(), "Tab reaches the scrolling warnings");
        keys(&ui, "End");
        settle();
        assert!(column() < original_top, "End reaches the second banner");
        let slot = find_id(&ui, WARNING_SLOT).absolute_position();
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(slot.x + 30.0, slot.y + 8.0),
            delta_x: 0.0,
            delta_y: 12000.0,
        });
        pump(500);
        settle();
        assert!(
            (column() - original_top).abs() < 0.5,
            "the wheel returns to the start"
        );

        step_focus(&ui, true);
        settle();
        assert!(
            actions_in_slot(),
            "Tab brings the warning action into the slot"
        );
        ui.set_view_h(480.0);
        settle();
        let (slot_top, _) = edges(&ui, WARNING_SLOT).expect("the resized slot");
        assert!(
            (column() - slot_top).abs() < 0.5,
            "resizing resets the scroll position"
        );
        assert!(actions_in_slot());

        ui.set_view_h(240.0);
        settle();
        let (slot_top, _) = edges(&ui, WARNING_SLOT).expect("the short slot");
        assert!(
            (column() - slot_top).abs() < 0.5,
            "shrinking starts at the top"
        );
        assert!(focus_warnings());
        keys(&ui, "End");
        settle();
        assert!(column() < slot_top);
        verdict.set_problem_banner_hidden(true);
        settle();
        assert!(!exists(&ui, WARNING_GROUP));
        let (slot_top, _) = edges(&ui, WARNING_SLOT).expect("the remaining trace warning");
        assert!(
            (column() - slot_top).abs() < 0.5,
            "dismissal returns to the start"
        );
        verdict.set_problem_banner_hidden(false);
        settle();
        let (slot_top, _) = edges(&ui, WARNING_SLOT).expect("the reopened slot");
        assert!(
            (column() - slot_top).abs() < 0.5,
            "the reopened warning starts at the top"
        );
    });
}
