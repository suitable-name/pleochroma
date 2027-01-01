//! Initial main-window size that fits the monitor it opens on, plus the side panel's
//! per-screen layout default that rides along with it.
//!
//! `ui/app.slint` asks for a 1600 x 900 logical window, which is the comfortable
//! working size for the editor dock plus a viewport. On a Full HD monitor at 125 %
//! scaling the usable area is only about 1536 x 830 logical pixels, so that request
//! would spill past the screen edge. This module shrinks a window that does not fit to a
//! fraction of the monitor it actually landed on, using the `winit` window behind Slint's
//! (via `WinitWindowAccessor::with_winit_window`). Nothing here sets a minimum: the
//! window stays freely resizable, and content clips instead of pushing the window
//! around (see the sizing notes at the top of `ui/app.slint`).
//!
//! The same fit pass also decides whether the resulting window is small enough that
//! the Tiers tab should start with its inspector collapsed and its dock narrower --
//! see [`apply_small_screen_layout_default`].

use crate::MainWindow;
use slint::{ComponentHandle, winit_030::WinitWindowAccessor};
use tracing::{debug, warn};

/// Fraction of the monitor's logical size a window may take; it applies at the start and
/// after a change of scale. The vertical fraction is lower because task bars and title bars
/// eat height, not width, and `winit` exposes no cross-platform work-area query.
const MAX_WIDTH_FRACTION: f32 = 0.94;
const MAX_HEIGHT_FRACTION: f32 = 0.88;

/// Below this fitted window height, the Tiers tab starts with its inspector
/// collapsed and its dock narrower -- a laptop/small-monitor default so a shorter
/// combined viewport+dock column leads with the tier table, not the inspector's own
/// fixed-height panel. Applied only once (at startup) and only while the user has
/// never adjusted the layout themselves -- see [`apply_small_screen_layout_default`].
/// Shown, never stored: the next start on a larger monitor shows the normal layout.
const SMALL_SCREEN_HEIGHT_THRESHOLD: f32 = 820.0;

/// Shrinks the freshly shown main window so it fits its monitor.
///
/// It also (see [`apply_small_screen_layout_default`]) applies the Tiers tab's small-screen
/// layout default if this is a small enough screen and the user has never touched the
/// layout themselves.
///
/// Must run after `show()`; the `winit` window is created lazily by the event loop, so
/// the fit is deferred to the first event-loop turn with a zero-length single-shot
/// timer. Enlarging never happens: a window that already fits is left alone, so a
/// remembered/OS-restored size is not clobbered. A maximized, full-screen or minimized
/// window is left alone too.
///
/// `editor_layout_touched` is the stored flag, which only a change the cutter made sets.
pub fn fit_initial_window_size(ui: &MainWindow, editor_layout_touched: bool) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        // Watched first: a monitor that is unknown now may be known after a move.
        watch_scale_changes(&ui);
        let Some(fitted_height) = fit_to_monitor(&ui) else {
            return;
        };
        apply_small_screen_layout_default(&ui, editor_layout_touched, fitted_height);
    });
}

/// Whether a window in this state keeps its size: that size is not the cutter's normal one.
const fn keeps_its_size(maximized: bool, fullscreen: bool, minimized: bool) -> bool {
    maximized || fullscreen || minimized
}

/// Fits the window to the monitor it is on, in the window's own effective scale, and returns
/// the window's logical height afterwards; `None` when the monitor is unknown. A maximized,
/// full-screen or minimized window is not resized.
pub(in crate::gui) fn fit_to_monitor<W: ComponentHandle>(window: &W) -> Option<f32> {
    let handle = window.window();
    // One scale for the monitor and the window: Slint's effective one (the OS scale or
    // the user's override), the scale the window's own logical size is measured in.
    let scale = handle.scale_factor();
    let physical = handle
        .with_winit_window(|winit_window| {
            winit_window
                .current_monitor()
                .or_else(|| winit_window.primary_monitor())
                .map(|monitor| {
                    let size = monitor.size();
                    (size.width, size.height)
                })
        })
        .flatten();
    let current = handle.size().to_logical(scale);
    let Some((target, height)) = physical.and_then(|p| fit_for_scale(p, scale, current)) else {
        warn!("Could not determine the monitor size; the window keeps its size.");
        return None;
    };
    if keeps_its_size(
        handle.is_maximized(),
        handle.is_fullscreen(),
        handle.is_minimized(),
    ) {
        return Some(current.height);
    }
    if let Some(size) = target {
        debug!(
            width = size.width,
            height = size.height,
            scale,
            "Fitting a window to its monitor"
        );
        handle.set_size(size);
    }
    Some(height.unwrap_or(current.height))
}

/// The fit of a window of logical size `current` to a monitor of `physical` pixels under
/// `scale`: the new size (`None` when it already fits) and the height it ends up with.
/// `None` for a monitor or scale that gives no size.
fn fit_for_scale(
    physical: (u32, u32),
    scale: f32,
    current: slint::LogicalSize,
) -> Option<(Option<slint::LogicalSize>, Option<f32>)> {
    let monitor = monitor_logical_size(physical, scale)?;
    let target = fitted_size(monitor, current);
    let height = target.map(|size| size.height);
    Some((target, height))
}

/// Whether `event` changes the window's effective scale (it moved to a monitor with another
/// scale, or the system scale changed), so the fit has to be done again.
const fn changes_scale(event: &slint::winit_030::winit::event::WindowEvent) -> bool {
    matches!(
        event,
        slint::winit_030::winit::event::WindowEvent::ScaleFactorChanged { .. }
    )
}

/// Fits the window again whenever its scale or monitor changes after startup. The fit runs
/// one turn later, once Slint has taken the new scale (the event is seen before that).
fn watch_scale_changes(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        #[cfg(not(feature = "ui-harness"))]
        if matches!(event, slint::winit_030::winit::event::WindowEvent::Focused(true)) {
            super::messages::work_in_main();
            crate::gui::editor::window_came_back();
        }
        if changes_scale(event) {
            let weak = weak.clone();
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                if let Some(ui) = weak.upgrade() {
                    fit_to_monitor(&ui);
                }
            });
        }
        slint::winit_030::EventResult::Propagate
    });
}

/// Applies the Tiers tab's small-screen layout default -- inspector collapsed,
/// dock narrowed -- when `fitted_height` is below
/// [`SMALL_SCREEN_HEIGHT_THRESHOLD`] and `editor_layout_touched` is `false`. A no-op
/// once the user has ever dragged a split handle or toggled a section themselves
/// (`editor_layout_touched`), so this never fights a layout the user chose.
pub fn apply_small_screen_layout_default(
    ui: &MainWindow,
    editor_layout_touched: bool,
    fitted_height: f32,
) {
    if editor_layout_touched || fitted_height >= SMALL_SCREEN_HEIGHT_THRESHOLD {
        return;
    }
    super::editor_layout::apply_small_screen_layout(ui);
}

/// The monitor's size in the logical pixels of the window's effective `scale` (physical
/// pixels divided by it); `None` for a scale that is not a positive number.
fn monitor_logical_size(physical: (u32, u32), scale: f32) -> Option<slint::LogicalSize> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    // A monitor side is far below 65536 pixels; a value beyond is no monitor.
    let width = f32::from(u16::try_from(physical.0).ok()?);
    let height = f32::from(u16::try_from(physical.1).ok()?);
    Some(slint::LogicalSize::new(width / scale, height / scale))
}

/// The size a window of `current` logical size is brought to on a monitor of logical size
/// `monitor`: each side is capped at a fraction of the monitor's and never enlarged.
/// `None` when no change is needed or the monitor gives no size.
fn fitted_size(
    monitor: slint::LogicalSize,
    current: slint::LogicalSize,
) -> Option<slint::LogicalSize> {
    if monitor.width <= 0.0 || monitor.height <= 0.0 {
        return None;
    }
    let width = current.width.min(monitor.width * MAX_WIDTH_FRACTION);
    let height = current.height.min(monitor.height * MAX_HEIGHT_FRACTION);
    let changed = (width - current.width).abs() > 0.5 || (height - current.height).abs() > 0.5;
    changed.then(|| slint::LogicalSize::new(width.floor(), height.floor()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::LogicalSize;

    const fn size(width: f32, height: f32) -> LogicalSize {
        LogicalSize::new(width, height)
    }

    /// A monitor, the window on it and the size the fit gives it.
    struct Row {
        monitor: LogicalSize,
        current: LogicalSize,
        fitted: Option<LogicalSize>,
    }

    const fn row(monitor: LogicalSize, current: LogicalSize, fitted: Option<LogicalSize>) -> Row {
        Row {
            monitor,
            current,
            fitted,
        }
    }

    #[test]
    fn an_enlarged_window_keeps_its_size_where_there_is_room() {
        let large = size(2400.0, 1300.0);
        let full_hd = size(1920.0, 1080.0);
        let square = size(1000.0, 1000.0);
        let scaled = size(1536.0, 864.0);
        let planner = size(1280.0, 820.0);
        let main = size(1280.0, 860.0);
        let rows = [
            row(size(3072.0, 1728.0), large, None),
            row(full_hd, large, Some(size(1804.0, 950.0))),
            row(full_hd, size(2400.0, 700.0), Some(size(1804.0, 700.0))),
            row(full_hd, size(1200.0, 1300.0), Some(size(1200.0, 950.0))),
            row(square, size(940.0, 880.0), None),
            row(square, size(940.4, 880.4), None),
            row(square, size(941.0, 880.0), Some(size(940.0, 880.0))),
            row(scaled, main, Some(size(1280.0, 760.0))),
            row(size(0.0, 864.0), main, None),
            row(size(1536.0, -1.0), main, None),
            row(scaled, planner, Some(size(1280.0, 760.0))),
            row(size(2560.0, 1440.0), planner, None),
            row(size(7680.0, 4320.0), planner, None),
            row(scaled, size(900.0, 600.0), None),
            row(size(0.0, 864.0), planner, None),
            row(size(1536.0, -1.0), planner, None),
        ];
        for Row {
            monitor,
            current,
            fitted,
        } in rows
        {
            assert_eq!(
                fitted_size(monitor, current),
                fitted,
                "{monitor:?} {current:?}"
            );
        }
    }

    #[test]
    fn a_maximized_full_screen_or_minimized_window_is_not_resized() {
        for state in 0_u8..8 {
            let (maximized, fullscreen) = (state & 1 != 0, state & 2 != 0);
            let minimized = state & 4 != 0;
            assert_eq!(
                keeps_its_size(maximized, fullscreen, minimized),
                state != 0,
                "{state}"
            );
        }
    }

    #[test]
    fn an_unknown_monitor_leaves_the_window_as_it_is() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            ui.window().set_size(size(2400.0, 1300.0));
            let before = ui.window().size();
            assert_eq!(fit_to_monitor(&ui), None);
            assert_eq!(ui.window().size(), before);
        });
    }

    #[test]
    fn the_small_screen_layout_is_shown_and_not_stored() {
        use crate::{
            EditorModel,
            gui::editor_layout::{
                apply_editor_layout_from_settings, setup_editor_layout_callbacks,
            },
            settings::{SettingsPersister, model::AppSettings},
        };
        use std::{path::Path, sync::Arc};

        /// A window started on the settings file, `height` logical pixels high.
        fn start(path: &Path, height: f32) -> (MainWindow, Arc<SettingsPersister>) {
            let (store, _) =
                SettingsPersister::load(path.to_path_buf()).expect("the settings load");
            let store = Arc::new(store);
            let ui = MainWindow::new().expect("the window");
            let settings = store.snapshot().settings;
            apply_editor_layout_from_settings(&ui, &settings);
            setup_editor_layout_callbacks(&ui, &store);
            let touched = settings.layout_flags.editor_layout_touched;
            apply_small_screen_layout_default(&ui, touched, height);
            pleochroma_cut_ui_units::pump(0);
            store.try_flush().expect("the settings are written");
            (ui, store)
        }

        /// What the settings file holds.
        fn on_disk(path: &Path) -> AppSettings {
            let (store, _) =
                SettingsPersister::load(path.to_path_buf()).expect("the settings load");
            store.snapshot().settings
        }

        pleochroma_cut_ui_units::on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let path = folder.path().join("settings.toml");
            let loaded = on_disk(&path);
            {
                let (ui, store) = start(&path, 780.0);
                let editor = ui.global::<EditorModel>();
                assert!(editor.get_inspector_collapsed());
                assert_eq!(editor.get_dock_width(), 600.0);
                assert_eq!(store.snapshot().settings, loaded);
                if path.exists() {
                    assert_eq!(on_disk(&path), loaded);
                }
            }
            {
                let (ui, store) = start(&path, 1300.0);
                let editor = ui.global::<EditorModel>();
                assert!(!editor.get_inspector_collapsed());
                assert_eq!(
                    editor.get_dock_width(),
                    AppSettings::default().editor_dock_width
                );
                assert_eq!(editor.get_inspector_height(), 380.0);
                store.update(|file| {
                    file.settings.editor_dock_width = 700.0;
                    file.settings.layout_flags.editor_layout_touched = true;
                });
                store.try_flush().expect("the settings are written");
            }
            let chosen = on_disk(&path);
            let (ui, store) = start(&path, 780.0);
            let editor = ui.global::<EditorModel>();
            assert!(!editor.get_inspector_collapsed());
            assert_eq!(editor.get_dock_width(), 700.0);
            assert_eq!(store.snapshot().settings, chosen);
        });
    }

    #[test]
    fn leaves_a_window_that_already_fits_alone() {
        let current = size(1600.0, 900.0);
        assert!(fitted_size(size(2560.0, 1440.0), current).is_none());
    }

    #[test]
    fn shrinks_to_a_scaled_full_hd_monitor() {
        let current = size(1600.0, 900.0);
        let fitted = fitted_size(size(1536.0, 864.0), current).expect("must shrink");
        assert_eq!(fitted.width, (1536.0f32 * MAX_WIDTH_FRACTION).floor());
        assert_eq!(fitted.height, (864.0f32 * MAX_HEIGHT_FRACTION).floor());
    }

    #[test]
    fn never_grows_a_window_the_os_already_clamped() {
        let current = size(1400.0, 800.0);
        assert!(fitted_size(size(3840.0, 2160.0), current).is_none());
    }

    /// A 1920 x 1080 monitor under a 200 % override is 960 x 540 logical, so a 1600 x 900
    /// window shrinks to it.
    #[test]
    fn the_window_scale_decides_the_monitor_size_and_so_the_fit() {
        let monitor = monitor_logical_size((1920, 1080), 2.0).expect("a valid scale");
        assert_eq!(monitor, size(960.0, 540.0));
        let current = size(1600.0, 900.0);
        let fitted = fitted_size(monitor, current).expect("must shrink");
        assert_eq!(fitted.width, (960.0f32 * MAX_WIDTH_FRACTION).floor());
        assert_eq!(fitted.height, (540.0f32 * MAX_HEIGHT_FRACTION).floor());
        assert!(monitor_logical_size((1920, 1080), 0.0).is_none());
        assert!(monitor_logical_size((1920, 1080), f32::NAN).is_none());
    }

    /// Under a 100 %, 150 % and 200 % override on a 1920 x 1080
    /// monitor the fitted window stays inside the monitor's logical size, so the content stays
    /// reachable; a window already smaller than the fit is left alone.
    #[test]
    fn the_fitted_window_stays_on_the_monitor_under_every_override() {
        let current = slint::LogicalSize::new(1600.0, 900.0);
        for scale in [1.0_f32, 1.5, 2.0] {
            let (target, height) = fit_for_scale((1920, 1080), scale, current).expect("a scale");
            let (width_limit, height_limit) = (1920.0 / scale, 1080.0 / scale);
            let size = target.unwrap_or(current);
            assert!(size.width <= width_limit, "{scale}: {} wide", size.width);
            assert!(size.height <= height_limit, "{scale}: {} high", size.height);
            assert_eq!(height, target.map(|fitted| fitted.height));
        }
        assert_eq!(
            fit_for_scale((3840, 2160), 1.0, size(2400.0, 1300.0)),
            Some((None, None))
        );
    }

    /// The same window moved from a 100 % to a 200 % scale is fitted
    /// again (the first fit left it alone), and only a scale event asks for it.
    #[test]
    fn a_scale_change_after_startup_fits_the_window_again() {
        use slint::winit_030::winit::event::WindowEvent;
        let current = slint::LogicalSize::new(1600.0, 900.0);
        assert!(
            fit_for_scale((1920, 1080), 1.0, current)
                .expect("a scale")
                .0
                .is_none()
        );
        let (refit, _) = fit_for_scale((1920, 1080), 2.0, current).expect("a scale");
        assert!(refit.is_some_and(|size| size.width <= 960.0 && size.height <= 540.0));
        assert!(!changes_scale(&WindowEvent::Focused(true)));
        assert!(!changes_scale(&WindowEvent::CloseRequested));
    }

    #[test]
    fn a_small_screen_folds_the_inspector_until_the_cutter_chooses() {
        use crate::{
            EditorModel, LayoutPart,
            gui::editor_layout::{
                apply_editor_layout_from_settings, setup_editor_layout_callbacks,
            },
            settings::{SettingsPersister, model::AppSettings},
        };
        use std::sync::Arc;

        pleochroma_cut_ui_units::on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                .expect("the settings open");
            let store = Arc::new(store);
            let ui = MainWindow::new().expect("the window");
            setup_editor_layout_callbacks(&ui, &store);
            let editor = ui.global::<EditorModel>();
            // Whether the layout was touched, the fitted height, whether the default applies.
            for (touched, height, applies) in [
                (false, 819.0, true),
                (false, 820.0, false),
                (false, 900.0, false),
                (true, 700.0, false),
            ] {
                let mut settings = AppSettings::default();
                settings.layout_flags.editor_layout_touched = touched;
                apply_editor_layout_from_settings(&ui, &settings);
                let stored = store.snapshot().settings;
                apply_small_screen_layout_default(&ui, touched, height);
                assert_eq!(editor.get_inspector_collapsed(), applies, "{height}");
                let width = if applies {
                    600.0
                } else {
                    settings.editor_dock_width
                };
                assert_eq!(editor.get_dock_width(), width, "{height}");
                assert_eq!(store.snapshot().settings, stored, "{height}");
                if applies {
                    // The first own change stores the layout in force.
                    editor.invoke_layout_edited(LayoutPart::TierTableFold);
                    let first = store.snapshot().settings;
                    assert!(first.layout_flags.editor_layout_touched);
                    assert!(first.section_flags.editor_inspector_collapsed);
                    assert_eq!(first.editor_dock_width, 600.0);
                }
            }
        });
    }

    #[test]
    fn ignores_a_degenerate_monitor() {
        let current = size(1600.0, 900.0);
        assert!(fitted_size(size(0.0, 0.0), current).is_none());
    }
}
