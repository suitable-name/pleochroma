//! The panel of the optical figures and the strip below it.

mod figures_layout;
mod problem_layout;

use super::*;
use crate::scrolling::turn_down;
use pleochroma::cast::f32_to_usize;
use pleochroma_cut_ui_units::{OpticalPanelUnit, TiltModel};
use slint::{
    Color, ComponentHandle, LogicalPosition, PhysicalSize, PlatformError,
    platform::{
        self, Platform, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::rc::Rc;

/// Fails when a view too short for both keeps the strip over the open panel, or the choice
/// flickers.
#[test]
fn the_strip_steps_back_only_for_the_panel() {
    on_ui_thread(|| {
        let rows = [
            (true, true, 1, true, false),
            (false, true, 1, false, true),
            (true, false, 1, true, false),
            (true, true, 0, false, false),
        ];
        for (panel_open, enabled, mode, panel, strip) in rows {
            let ui = diagnosed(mode, 1100.0);
            ui.set_view_h(380.0);
            let optical = ui.global::<OpticalModel>();
            optical.set_panel_open(panel_open);
            optical.set_enabled(enabled);
            settle();
            let case = format!("open {panel_open}, enabled {enabled}, mode {mode}");
            assert_eq!(panel_edges(&ui).is_some(), panel, "{case}: panel");
            assert_eq!(strip_edges(&ui).is_some(), strip, "{case}: strip");
        }

        let ui = diagnosed(1, 1100.0);
        ui.set_view_h(380.0);
        settle();
        for round in 0..5 {
            pump(100);
            assert!(panel_edges(&ui).is_some(), "round {round}: panel");
            assert!(strip_edges(&ui).is_none(), "round {round}: strip");
        }
        ui.global::<TiltModel>().set_dialog_open(true);
        settle();
        assert!(panel_edges(&ui).is_none(), "no panel under the dialog");
        assert!(strip_edges(&ui).is_some(), "the strip is back");
    });
}

/// Fails when the limit changes where nothing else is mounted below the panel, or a bound of its
/// height no longer holds.
#[test]
fn the_panel_uses_the_whole_view_without_a_strip() {
    on_ui_thread(|| {
        let ui = diagnosed(1, 1100.0);
        ui.global::<OpticalModel>().set_enabled(false);
        let panel_at = |height: f32| {
            ui.set_view_h(height);
            settle();
            panel_edges(&ui).expect("the panel")
        };

        for height in [200.0, 400.0] {
            let (top, bottom) = panel_at(height);
            let (pill, _) = edges(&ui, "SolidViewportToolbar::status-pill").expect("the pill");
            assert!(bottom > top, "the panel has scrolling room at {height}");
            assert!(
                (bottom - (pill - 16.0)).abs() < 0.5,
                "above the bottom row: {bottom}"
            );
        }
        let (top, bottom) = panel_at(1000.0);
        assert!(
            (bottom - top - 420.0).abs() < 0.5,
            "the cap: {}",
            bottom - top
        );
    });
}

const DIAGNOSTICS_SCROLL: &str = "OpticalPanel::controls-scroll";

fn within_diagnostics_scroll(ui: &impl ComponentHandle, element: &ElementHandle) -> bool {
    let scroll = find_id(ui, DIAGNOSTICS_SCROLL);
    let top = scroll.absolute_position().y;
    let bottom = top + scroll.size().height;
    let at = element.absolute_position().y;
    at >= top - 0.5 && at + element.size().height <= bottom + 0.5
}

/// Reaches the full control with the same wheel interaction used by a reader.
fn reveal_diagnostics(
    ui: &impl ComponentHandle,
    role: AccessibleRole,
    label: &str,
) -> ElementHandle {
    for _ in 0..30 {
        if exists(ui, label) {
            let item = find(ui, role, label);
            if within_diagnostics_scroll(ui, &item) {
                let scroll = find_id(ui, DIAGNOSTICS_SCROLL);
                let left = scroll.absolute_position().x;
                let origin = item.absolute_position().x;
                assert!(origin >= left && origin + item.size().width <= left + scroll.size().width);
                return item;
            }
        }
        turn_down(ui, DIAGNOSTICS_SCROLL);
    }
    panic!("{label:?} never came completely into the diagnostics panel");
}

fn control_rect(handle: &ElementHandle) -> (f32, f32, f32, f32) {
    let (at, size) = (handle.absolute_position(), handle.size());
    (at.x, at.y, size.width, size.height)
}

const NEUTRAL_MAP: &str = "Diagnostic Map on Neutral Stone";

/// Find the real caption after scrolling, and prove that it lies entirely in the input area.
fn neutral_map_caption(ui: &impl ComponentHandle) -> ElementHandle {
    let neutral = reveal_diagnostics(ui, AccessibleRole::Checkbox, NEUTRAL_MAP);
    assert_eq!(
        neutral.accessible_description().as_deref(),
        Some("Show the map on a plain gray stone instead of over the picture."),
    );
    let touch = neutral
        .query_descendants()
        .match_id("CheckBox::touch-area")
        .find_first()
        .expect("the Fluent checkbox has its own pointer input surface");
    let neutral_row = find_id(ui, "OpticalPanel::neutral-map");
    let caption = neutral_row
        .query_descendants()
        .match_id("OpticalCheck::label")
        .find_first()
        .expect("the visible caption of the neutral map");
    let label = control_rect(&caption);
    let (caption_x, caption_y, caption_width, caption_height) = label;
    assert!(
        within_diagnostics_scroll(ui, &caption),
        "caption {label:?} is clipped vertically"
    );
    for hit_box in [control_rect(&neutral), control_rect(&touch)] {
        let (x, y, width, height) = hit_box;
        assert!(
            caption_width > 0.0
                && caption_height > 0.0
                && caption_x >= x
                && caption_x + caption_width <= x + width
                && caption_y >= y
                && caption_y + caption_height <= y + height,
            "the native check box must take input over its entire caption: caption {label:?}, hit box {hit_box:?}"
        );
    }
    caption
}

fn toggle_neutral_map(optical: &OpticalModel<'_>, caption: &ElementHandle) {
    let before = optical.get_map_mode();
    click(caption);
    assert_ne!(
        optical.get_map_mode(),
        before,
        "clicking the caption must toggle the map"
    );
}

// Keep rasterization local to this test thread. The adapter has no process event-loop proxy.
struct CaptionTestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for CaptionTestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn caption_ink_span(ui: &OpticalPanelUnit, caption: &ElementHandle) -> usize {
    let image = ui
        .window()
        .take_snapshot()
        .expect("the software renderer draws the panel");
    let (x, y, width, height) = control_rect(caption);
    let columns = f32_to_usize(x.ceil())..f32_to_usize((x + width).floor());
    let lines = f32_to_usize(y.ceil())..f32_to_usize((y + height).floor());
    let stride = usize::try_from(image.width()).expect("the snapshot width fits in memory") * 4;
    assert!(
        columns.start < columns.end
            && lines.start < lines.end
            && columns.end <= stride / 4
            && lines.end
                <= usize::try_from(image.height()).expect("the snapshot height fits in memory"),
        "caption {:?} is outside the {}x{} snapshot",
        control_rect(caption),
        image.width(),
        image.height()
    );
    let ink = rgb_of(ui.get_caption_ink());
    let contrast = rgb_distance(ink, rgb_of(ui.get_panel_background()));
    assert!(
        contrast > 0,
        "the caption should contrast with its background"
    );
    let mut ink_lines = lines.filter(|&line| {
        let start = line * stride;
        image.as_bytes()[start + columns.start * 4..start + columns.end * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|rgba| rgb_distance(ink, [rgba[0], rgba[1], rgba[2]]) * 2 < contrast)
    });
    let first = ink_lines
        .next()
        .expect("the real caption paints visible ink");
    ink_lines.next_back().map_or(1, |last| last - first + 1)
}

fn rgb_of(color: Color) -> [u8; 3] {
    [color.red(), color.green(), color.blue()]
}

fn rgb_distance(left: [u8; 3], right: [u8; 3]) -> u16 {
    left.into_iter()
        .zip(right)
        .map(|(a, b)| u16::from(a.abs_diff(b)))
        .sum()
}

/// Use actual font metrics to choose widths that fit a single line and require a soft wrap.
#[test]
fn the_neutral_map_caption_wraps_and_keeps_its_full_hitbox() {
    let thread = std::thread::Builder::new()
        .name("ui-unit-caption".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(check_caption_wrap_and_hitbox)
        .expect("a thread for the software caption test");
    if let Err(panic) = thread.join() {
        std::panic::resume_unwind(panic);
    }
}

fn check_caption_wrap_and_hitbox() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    platform::set_platform(Box::new(CaptionTestPlatform(window)))
        .expect("a fresh platform on the caption test thread");
    let ui = OpticalPanelUnit::new().expect("the unit is built");
    assert_eq!((ui.get_unit_width(), ui.get_unit_height()), (760.0, 1600.0));
    // Install a real font before measuring and give the rows only the short panel's scroll space.
    ui.set_use_platform_font(true);
    pleochroma_cut_ui_units::resize!(ui, 760.0, 240.0);
    assert_eq!(ui.window().size(), PhysicalSize::new(760, 240));
    ui.set_panel_height(200.0);
    ui.set_caption_probe(NEUTRAL_MAP.into());
    settle();

    let single_width = ui.get_single_line_width();
    let single_height = ui.get_single_line_height();
    let wide = neutral_map_caption(&ui);
    let wide_size = wide.size();
    assert!(
        single_width > 0.0
            && single_height > 0.0
            && wide_size.width >= single_width
            && wide_size.height >= single_height,
        "wide caption {wide_size:?}, natural single line {single_width}x{single_height}"
    );
    let wide_ink = caption_ink_span(&ui, &wide);
    let one_line_pixels = f32_to_usize(single_height.ceil()) + 1;
    assert!(
        wide_ink <= one_line_pixels,
        "wide caption {wide_size:?} paints {wide_ink} px vertically, one line is {single_height} px"
    );
    let optical = ui.global::<OpticalModel>();
    assert!(!optical.get_map_mode(), "the map starts over the picture");
    toggle_neutral_map(&optical, &wide);

    // Allow for the measured horizontal overhead while choosing a label width that
    // wraps the caption and still leaves space for every control at its minimum.
    let panel_width = find(&ui, AccessibleRole::Groupbox, "Optical Diagnostics Panel")
        .size()
        .width;
    let wrap_below = panel_width - wide_size.width + single_width;
    let minimum = ui.get_panel_minimum_width();
    assert!(
        minimum + 1.0 < wrap_below,
        "panel {panel_width}, caption {}, measured minimum {minimum}, wrap below {wrap_below}",
        wide_size.width
    );
    ui.set_panel_width(f32::midpoint(minimum, wrap_below));
    settle();

    let narrow = neutral_map_caption(&ui);
    let narrow_size = narrow.size();
    ui.set_caption_probe_width(narrow_size.width);
    settle();
    let wrapped_height = ui.get_wrapped_caption_height();
    let narrow_ink = caption_ink_span(&ui, &narrow);
    assert!(
        narrow_size.width < single_width
            && wrapped_height > single_height
            && narrow_size.height + 0.5 >= wrapped_height
            && narrow_ink > one_line_pixels
            && narrow_ink <= f32_to_usize(wrapped_height.ceil()) + 1,
        "narrow caption {narrow_size:?} paints {narrow_ink} px vertically, wide {wide_size:?} paints {wide_ink} px, natural {single_width}x{single_height}, measured wrapped height {wrapped_height}"
    );
    toggle_neutral_map(&optical, &narrow);
    assert!(
        !optical.get_map_mode(),
        "the second caption press restores the map"
    );
}

#[test]
fn the_short_panel_scrolls_controls_and_the_readout_then_gives_back_the_chips() {
    const READOUT: &str = "Entry at the crown. Light exits the pavilion.";
    on_ui_thread(|| {
        let ui = diagnosed(1, 1100.0);
        let optical = ui.global::<OpticalModel>();
        let settings = ui.global::<SettingsModel>();
        settings.set_stone_pose_chip("On the tray".into());
        ui.set_view_h(600.0);
        settle();

        let (chips_top, chips_bottom) =
            edges(&ui, "DesignOverlays::chips-lane").expect("the pose chip");
        let (pill_top, _) =
            edges(&ui, "SolidViewportToolbar::status-pill").expect("the status pill");
        let first = || find(&ui, AccessibleRole::Checkbox, "Enable Optical Diagnostics");
        let usable = first().size().height + 20.0;
        optical.set_hover_text(READOUT.into());
        settle();
        let pinned = find(&ui, AccessibleRole::Text, READOUT);
        assert!(
            !within_diagnostics_scroll(&ui, &pinned),
            "the tall panel pins its readout"
        );
        assert_eq!(
            ElementHandle::find_by_accessible_label(&ui, READOUT).count(),
            1
        );

        ui.set_view_h(chips_top + usable + (600.0 - pill_top) + 16.0);
        settle();

        let (panel_top, panel_bottom) = panel_edges(&ui).expect("the short panel");
        let (pill_top, _) =
            edges(&ui, "SolidViewportToolbar::status-pill").expect("the status pill");
        assert!(chips_bottom > panel_top, "the panel took the chips' lane");
        assert!(!exists_id(&ui, "DesignOverlays::chips-lane"));
        assert!(panel_bottom <= pill_top);
        assert!(within_diagnostics_scroll(&ui, &first()));

        let scroller_focused = (0..64).any(|_| {
            step_focus(&ui, true);
            holds_focus(&ui, "OpticalPanel::diagnostic-keys")
        });
        assert!(scroller_focused, "Tab reaches the diagnostic scroll area");
        keys(&ui, "End");
        settle();
        let readout = find(&ui, AccessibleRole::Text, READOUT);
        assert!(within_diagnostics_scroll(&ui, &readout));
        assert_eq!(
            ElementHandle::find_by_accessible_label(&ui, READOUT).count(),
            1
        );

        let panel = find(&ui, AccessibleRole::Groupbox, "Optical Diagnostics Panel");
        let origin = panel.absolute_position();
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(origin.x + 8.0, origin.y + 8.0),
            delta_x: 0.0,
            delta_y: 12000.0,
        });
        pump(500);
        settle();
        assert!(
            within_diagnostics_scroll(&ui, &first()),
            "the wheel reaches the first control again"
        );
        optical.set_panel_open(false);
        settle();
        assert!(panel_edges(&ui).is_none());
        assert!(exists_id(&ui, "DesignOverlays::chips-lane"));
        assert_eq!(settings.get_stone_pose_chip().as_str(), "On the tray");
    });
}
