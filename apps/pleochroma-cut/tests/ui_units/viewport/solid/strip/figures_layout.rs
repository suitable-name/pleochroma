//! The figures and Diagnostics in a narrow Design viewport column.

use super::{problem_layout::set_problem, *};
use pleochroma_cut_ui_units::{BaselineModel, ManipulateModel, PleoFigure, PreferencesModel};
use slint::{ModelRc, VecModel};
use uiprobe::view::geometry::Rect;

const FIGURES: &str = "DesignOverlays::edit-figures";
const PANEL: &str = "DesignOverlays::optical-panel";
const PILL: &str = "SolidViewportToolbar::status-pill";
const CHIPS: &str = "DesignOverlays::chips-lane";
const BANNERS: &str = "DesignOverlays::banners";
const LEGEND: &str = "DesignOverlays::optical-strip";
const FIRST_CONTROL: &str = "Enable Optical Diagnostics";

fn element_rect(element: &ElementHandle) -> Rect {
    let (x, y, width, height) = control_rect(element);
    Rect::new(x, y, width, height)
}

fn rect(ui: &SolidViewportUnit, id: &str) -> Rect {
    element_rect(&find_id(ui, id))
}

fn assert_diagnostics_clear(ui: &SolidViewportUnit, figures: Rect) -> Rect {
    let panel = rect(ui, PANEL);
    let status = rect(ui, PILL);
    let warning = rect(ui, BANNERS);
    assert!(!figures.is_empty() && !panel.is_empty() && !status.is_empty());
    assert!(warning.bottom() <= figures.y);
    assert!(warning.bottom() <= panel.y);
    assert!(
        panel.intersect(&figures).is_none(),
        "{panel:?} overlaps {figures:?}"
    );
    assert!(figures.bottom() <= status.y && panel.bottom() <= status.y);
    if exists_id(ui, LEGEND) {
        let legend = rect(ui, LEGEND);
        assert!(figures.bottom() <= legend.y && panel.bottom() <= legend.y);
        assert!(legend.bottom() <= status.y);
    }
    panel
}

fn diagnosed_with_figures(width: f32, rows: usize) -> SolidViewportUnit {
    let ui = diagnosed(1, width);
    ui.set_view_h(720.0);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let baseline = ui.global::<BaselineModel>();
    let figure = PleoFigure {
        name: "Brilliance".into(),
        short: "Bril.".into(),
        value: "56 %".into(),
        ..PleoFigure::default()
    };
    baseline.set_card_folded(ModelRc::new(VecModel::from(vec![figure.clone(); 3])));
    baseline.set_card_open(ModelRc::new(VecModel::from(vec![figure; rows])));
    baseline.set_card_compared(true);
    set_problem(
        &ui,
        "Too much of the face reads dark in this view. Try another cut.",
    );
    ui
}

fn exercise_scrolling_controls(ui: &SolidViewportUnit) {
    const READOUT: &str = "The ray enters at the crown.\nIt leaves at the pavilion.";
    let optical = ui.global::<OpticalModel>();
    assert!(optical.get_enabled());
    optical.set_hover_text(READOUT.into());
    settle();

    let first = find(ui, AccessibleRole::Checkbox, FIRST_CONTROL);
    assert!(within_diagnostics_scroll(ui, &first));
    let initial = first.absolute_position().y;
    assert!((0..64).any(|_| {
        step_focus(ui, true);
        holds_focus(ui, "OpticalPanel::diagnostic-keys")
    }));
    keys(ui, "End");
    settle();

    assert!(
        first.absolute_position().y < initial,
        "End scrolls the controls"
    );
    let readout = find(ui, AccessibleRole::Text, READOUT);
    assert!(
        within_diagnostics_scroll(ui, &readout),
        "End fully reveals the final readout"
    );

    let panel = rect(ui, PANEL);
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(panel.x + 10.0, panel.y + 10.0),
        delta_x: 0.0,
        delta_y: 12000.0,
    });
    pump(500);
    settle();
    let first = find(ui, AccessibleRole::Checkbox, FIRST_CONTROL);
    assert!(
        within_diagnostics_scroll(ui, &first),
        "the wheel returns to the first control"
    );
    click(&first);
    assert!(!optical.get_enabled());
    settle();

    let first = find(ui, AccessibleRole::Checkbox, FIRST_CONTROL);
    click(&first);
    assert!(optical.get_enabled());
    optical.set_hover_text("".into());
}

#[test]
fn diagnostics_stack_below_folded_and_expanded_figures_in_a_narrow_column() {
    on_ui_thread(|| {
        let ui = diagnosed_with_figures(394.0, 24);
        let folded = rect(&ui, FIGURES);
        let panel = assert_diagnostics_clear(&ui, folded);
        assert!(
            folded.bottom() <= panel.y,
            "empty chips must still leave the card clear"
        );
        assert!(exists_id(&ui, LEGEND));

        ui.global::<SettingsModel>()
            .set_stone_pose_chip("On the tray".into());
        settle();
        let panel = assert_diagnostics_clear(&ui, folded);
        let chips = rect(&ui, CHIPS);
        assert!(!chips.is_empty());
        assert!(folded.bottom() <= chips.y && chips.bottom() <= panel.y);

        click(&find(&ui, AccessibleRole::Button, "Show Figures"));
        settle();
        let expanded = rect(&ui, FIGURES);
        assert!(expanded.h > folded.h);
        let panel = assert_diagnostics_clear(&ui, expanded);
        assert!(expanded.bottom() <= panel.y);
        assert!(exists(&ui, "Fold Figures"));
        assert!(exists(&ui, "VS BASELINE"));
        assert!(
            !exists_id(&ui, LEGEND),
            "the legend yields to the expanded card and panel"
        );

        let model = ui.global::<SolidPreviewModel>();
        let framing = model.get_frame_top_cover();
        let manipulate = ui.global::<ManipulateModel>();
        manipulate.set_hint_text("Drag its handles to adjust".into());
        settle();
        assert_diagnostics_clear(&ui, rect(&ui, FIGURES));
        assert!((model.get_frame_top_cover() - framing).abs() < 0.5);

        exercise_scrolling_controls(&ui);
        manipulate.set_hint_text("".into());
        ui.set_view_w(520.0);
        settle();
        let figures = rect(&ui, FIGURES);
        let panel = assert_diagnostics_clear(&ui, figures);
        assert!(panel.x < figures.right() && figures.bottom() <= panel.y);

        ui.set_view_w(1220.0);
        settle();
        let figures = rect(&ui, FIGURES);
        let panel = assert_diagnostics_clear(&ui, figures);
        assert!(figures.right() <= panel.x && panel.y < figures.bottom());
    });
}

#[test]
fn diagnostics_switch_lanes_where_the_panel_clears_the_figures_width() {
    on_ui_thread(|| {
        let ui = diagnosed_with_figures(870.0, 3);
        let figures = rect(&ui, FIGURES);
        let panel = assert_diagnostics_clear(&ui, figures);
        let boundary = figures.right() + panel.w + (ui.get_view_w() - panel.right());

        ui.set_view_w(boundary - 0.5);
        settle();
        let figures = rect(&ui, FIGURES);
        let panel = assert_diagnostics_clear(&ui, figures);
        assert!(panel.x < figures.right() && figures.bottom() <= panel.y);

        ui.set_view_w(boundary + 0.5);
        settle();
        let figures = rect(&ui, FIGURES);
        let panel = assert_diagnostics_clear(&ui, figures);
        assert!(figures.right() <= panel.x && panel.y < figures.bottom());
    });
}

#[test]
fn diagnostics_also_clear_the_figures_of_a_library_view() {
    on_ui_thread(|| {
        let ui = diagnosed(1, 394.0);
        ui.set_view_h(800.0);
        let viewport = ui.global::<ViewportModel>();
        viewport.set_view_owner(2);
        viewport.set_figures_measured(true);
        viewport.set_gpu_status_text("The trace renderer changed.".into());
        settle();

        let figures = || {
            element_rect(
                &ElementHandle::find_by_element_type_name(&ui, "LiveFigures")
                    .next()
                    .expect("the library figures are mounted"),
            )
        };
        let folded = figures();
        assert_diagnostics_clear(&ui, folded);
        click(&find(&ui, AccessibleRole::Button, "Show Figures"));
        settle();
        let expanded = figures();
        assert!(expanded.h > folded.h);
        assert!(expanded.bottom() <= assert_diagnostics_clear(&ui, expanded).y);
    });
}

/// The legend stays above the status row in the short traced picture, and its wrapped
/// caveat stays reachable through keyboard scrolling and after enlarging the picture.
#[test]
fn the_legend_scrolls_in_the_short_traced_picture() {
    on_ui_thread(|| {
        const KEYBOARD: &str = "OpticalStrip::legend-keys";
        const LAYERS: &str = "OpticalStrip::layers";
        const TEXT: &str = "OpticalStrip::caveat";
        let ui = diagnosed(1, 380.0);
        // The testing backend shapes soft wraps only when it uses a platform font.
        ui.set_use_platform_font(true);
        ui.set_view_h(254.0);
        let optical = ui.global::<OpticalModel>();
        optical.set_status(
            "Each layer shows the result of tracing the current design. ".repeat(5).into(),
        );
        optical.set_windowing(true);
        optical.set_extinction(true);
        optical.set_brilliance(true);
        optical.set_fire(true);
        optical.set_scintillation(true);
        settle();
        assert!(optical.get_panel_open());
        assert!(exists_id(&ui, PANEL));
        assert!(!exists_id(&ui, LEGEND));

        click(&find(&ui, AccessibleRole::Button, "Optical Diagnostics"));
        settle();
        assert!(!optical.get_panel_open());
        let legend = rect(&ui, LEGEND);
        let modes = rect(&ui, "SolidViewportToolbar::modes");
        assert!(legend.h >= 44.0 && modes.bottom() <= legend.y);
        assert!(legend.bottom() + 8.0 <= rect(&ui, PILL).y + 0.5);
        let first = rect(&ui, LAYERS);
        assert!(first.y >= legend.y && first.y < legend.bottom());
        assert!(
            !exists_id(&ui, TEXT),
            "the caveat starts below the visible strip {legend:?}, after the layers {first:?}",
        );
        assert!((0..64).any(|_| {
            step_focus(&ui, true);
            holds_focus(&ui, KEYBOARD)
        }));
        keys(&ui, "End");
        settle();
        let end = rect(&ui, TEXT);
        assert!(
            end.y + 0.5 < first.bottom()
                && end.bottom() > legend.y
                && end.bottom() <= legend.bottom() + 0.5,
            "End must move the caveat up and expose its last line: layers {first:?}, caveat {end:?}, strip {legend:?}",
        );
        keys(&ui, "Home");
        settle();
        assert!((rect(&ui, LAYERS).y - first.y).abs() <= 0.5);
        assert!(!exists_id(&ui, TEXT), "Home restores the opening lines");

        ui.set_view_w(920.0);
        ui.set_view_h(640.0);
        settle();
        let wide_caveat = rect(&ui, TEXT);
        assert!(
            wide_caveat.h > 0.0 && end.h > wide_caveat.h + 0.5,
            "the caveat must use additional lines at the short viewport's narrower width",
        );
        assert!(rect(&ui, LEGEND).contains(&wide_caveat, 0.5));
        assert!(rect(&ui, LEGEND).bottom() + 8.0 <= rect(&ui, PILL).y + 0.5);
    });
}

/// A warning and a pose chip in a short traced picture still leave real room for the first
/// diagnostics control. Closing the popover restores the legend in that same picture.
#[test]
fn short_diagnostics_keeps_its_checkbox_and_restores_the_legend() {
    on_ui_thread(|| {
        let ui = diagnosed_with_figures(380.0, 12);
        ui.set_view_h(360.0);
        let optical = ui.global::<OpticalModel>();
        optical.set_enabled(false);
        ui.global::<SettingsModel>().set_stone_pose_chip("On the tray".into());
        set_problem(
            &ui,
            &"Too much of the face reads dark in this view. Try another cut. ".repeat(9),
        );
        for enabled in [false, true] {
            settle();
            let panel = rect(&ui, PANEL);
            let banner = rect(&ui, BANNERS);
            let pill = rect(&ui, PILL);
            let first = find(&ui, AccessibleRole::Checkbox, FIRST_CONTROL);
            let check = element_rect(&first);
            let scroll = rect(&ui, DIAGNOSTICS_SCROLL);
            assert!(banner.h >= 28.0 && banner.bottom() <= panel.y + 0.5);
            assert!(panel.h < 160.0 && panel.bottom() + 16.0 <= pill.y + 0.5);
            assert!(
                !check.is_empty() && scroll.contains(&check, 0.5) && panel.contains(&check, 0.5),
                "enabled {enabled}: checkbox {check:?}, scroller {scroll:?}, panel {panel:?}",
            );
            assert_eq!(first.accessible_checked(), Some(enabled));
            assert!(!exists_id(&ui, LEGEND));
            if !enabled {
                first.mock_single_click(slint::platform::PointerEventButton::Left);
            }
        }
        assert!(optical.get_enabled());

        click(&find(&ui, AccessibleRole::Button, "Optical Diagnostics"));
        settle();
        assert!(!optical.get_panel_open());
        assert!(!exists_id(&ui, PANEL));
        let legend = rect(&ui, LEGEND);
        let banner = rect(&ui, BANNERS);
        let pill = rect(&ui, PILL);
        let chips = rect(&ui, CHIPS);
        assert!(banner.h >= 28.0 && banner.bottom() <= legend.y + 0.5);
        assert!(!chips.is_empty() && chips.bottom() <= legend.y + 0.5);
        assert!(!legend.is_empty() && legend.bottom() <= pill.y + 0.5);
        if exists_id(&ui, FIGURES) {
            assert!(rect(&ui, FIGURES).bottom() <= legend.y + 0.5);
        }
    });
}
