//! Persists the side panel's Tiers width, inspector height and section collapse states.
//!
//! [`apply_editor_layout_from_settings`] restores them at startup and
//! [`setup_editor_layout_callbacks`] writes them back when the cutter changes one.
//!
//! The chosen layout is held here as a value; the properties of `EditorModel` are only what
//! shows. A clamp, a lesson or an automatic fold writes a property and changes nothing here.

use crate::{
    EditorModel, LayoutPart, MainWindow,
    gui::window_local::window_local,
    settings::{SettingsPersister, model::AppSettings},
};
use slint::ComponentHandle;
use std::sync::Arc;

/// Minimum inspector height while the Edit layout is untouched.
///
/// Taller than `AppSettings::DEFAULT_EDITOR_INSPECTOR_HEIGHT`, so the Tier tab's `ScrollView`
/// shows its title and the Angle, Meets, Name and Indices rows. The Save/Add Tier row sits
/// outside that scroll area and needs about 38 px more. Applied in
/// [`apply_editor_layout_from_settings`] only while `editor_layout_touched` is `false`; a saved
/// height is used as it is.
const FIRST_RUN_INSPECTOR_HEIGHT: f32 = 380.0;

/// The Tiers tab's dock width on a small screen: narrower than
/// `AppSettings::DEFAULT_EDITOR_DOCK_WIDTH` (640px), so the viewport still gets reasonable room
/// on a shorter or narrower monitor.
const SMALL_SCREEN_DOCK_WIDTH: f32 = 600.0;

/// The Tiers tab's layout: what the cutter chose, or the start-up default while nothing was
/// chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct EditorLayout {
    dock_width: f32,
    inspector_height: f32,
    inspector_collapsed: bool,
    tier_table_collapsed: bool,
}

impl Default for EditorLayout {
    fn default() -> Self {
        Self::at_start(&AppSettings::default())
    }
}

impl EditorLayout {
    /// The layout the app starts with from `settings`.
    const fn at_start(settings: &AppSettings) -> Self {
        let inspector_height = if settings.layout_flags.editor_layout_touched {
            settings.editor_inspector_height
        } else {
            settings
                .editor_inspector_height
                .max(FIRST_RUN_INSPECTOR_HEIGHT)
        };
        Self {
            dock_width: settings.editor_dock_width,
            inspector_height,
            inspector_collapsed: settings.section_flags.editor_inspector_collapsed,
            tier_table_collapsed: settings.section_flags.editor_tier_table_collapsed,
        }
    }

    /// This layout with the inspector folded and the dock narrowed.
    const fn for_small_screen(self) -> Self {
        Self {
            dock_width: SMALL_SCREEN_DOCK_WIDTH,
            inspector_collapsed: true,
            ..self
        }
    }

    /// This layout with `part` taken from `shown`.
    const fn with_edit(self, part: LayoutPart, shown: Self) -> Self {
        match part {
            LayoutPart::DockWidth => Self {
                dock_width: shown.dock_width,
                ..self
            },
            LayoutPart::InspectorHeight => Self {
                inspector_height: shown.inspector_height,
                ..self
            },
            LayoutPart::InspectorFold => Self {
                inspector_collapsed: shown.inspector_collapsed,
                ..self
            },
            LayoutPart::TierTableFold => Self {
                tier_table_collapsed: shown.tier_table_collapsed,
                ..self
            },
        }
    }

    /// What the window shows.
    fn shown(ui: &MainWindow) -> Self {
        let editor = ui.global::<EditorModel>();
        Self {
            dock_width: editor.get_dock_width(),
            inspector_height: editor.get_inspector_height(),
            inspector_collapsed: editor.get_inspector_collapsed(),
            tier_table_collapsed: editor.get_tier_table_collapsed(),
        }
    }

    fn show(self, ui: &MainWindow) {
        let editor = ui.global::<EditorModel>();
        editor.set_dock_width(self.dock_width);
        editor.set_inspector_height(self.inspector_height);
        editor.set_inspector_collapsed(self.inspector_collapsed);
        editor.set_tier_table_collapsed(self.tier_table_collapsed);
    }

    /// Writes the layout into `settings` as one the cutter chose.
    const fn store(self, settings: &mut AppSettings) {
        settings.editor_dock_width = self.dock_width;
        settings.editor_inspector_height = self.inspector_height;
        settings.section_flags.editor_inspector_collapsed = self.inspector_collapsed;
        settings.section_flags.editor_tier_table_collapsed = self.tier_table_collapsed;
        settings.layout_flags.editor_layout_touched = true;
    }

    /// Whether `settings` already hold this layout as one the cutter chose.
    fn is_stored_in(self, settings: &AppSettings) -> bool {
        settings.layout_flags.editor_layout_touched && Self::at_start(settings) == self
    }
}

window_local! {
    /// The layout in force.
    static LAYOUT: EditorLayout, holds: |_| false;
}

/// Applies the persisted Edit layout to `EditorModel`. Called once, before the library is
/// opened and directly before [`setup_editor_layout_callbacks`].
pub(super) fn apply_editor_layout_from_settings(ui: &MainWindow, s: &AppSettings) {
    let layout = EditorLayout::at_start(s);
    LAYOUT.set(layout);
    layout.show(ui);
}

/// Folds the inspector and narrows the dock for a small screen. Nothing is stored: it is not the
/// cutter's choice.
pub(super) fn apply_small_screen_layout(ui: &MainWindow) {
    let layout = LAYOUT.with_mut(|layout| {
        *layout = layout.for_small_screen();
        *layout
    });
    layout.show(ui);
}

/// Persists the Edit layout through the same debounced writer as the other settings.
///
/// `EditorModel.layout_edited` is fired by the controls the cutter uses and names the part that
/// changed. The first change stores the whole layout in force, so the next start looks as it
/// was left; later ones change their own part.
///
/// Also sets `AppSettings::editor_layout_touched`, which turns off the small-screen default of
/// `window_sizing` for good: nothing resets it to `false`.
pub(super) fn setup_editor_layout_callbacks(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store = settings_store.clone();
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_layout_edited(move |part| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let shown = EditorLayout::shown(&ui);
        let layout = LAYOUT.with_mut(|layout| {
            *layout = layout.with_edit(part, shown);
            *layout
        });
        if !settings_store.read(|file| layout.is_stored_in(&file.settings)) {
            settings_store.update(|s| layout.store(&mut s.settings));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LibraryModel, ParametersModel};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
    use slint::{
        LogicalPosition, LogicalSize,
        platform::{PointerEventButton, WindowEvent},
    };

    const BASE: EditorLayout = EditorLayout {
        dock_width: 640.0,
        inspector_height: 380.0,
        inspector_collapsed: false,
        tier_table_collapsed: false,
    };

    #[test]
    fn an_edit_changes_its_own_part_only() {
        let shown = EditorLayout {
            dock_width: 700.0,
            inspector_height: 310.0,
            inspector_collapsed: true,
            tier_table_collapsed: true,
        };
        for (part, expected) in [
            (
                LayoutPart::DockWidth,
                EditorLayout {
                    dock_width: 700.0,
                    ..BASE
                },
            ),
            (
                LayoutPart::InspectorHeight,
                EditorLayout {
                    inspector_height: 310.0,
                    ..BASE
                },
            ),
            (
                LayoutPart::InspectorFold,
                EditorLayout {
                    inspector_collapsed: true,
                    ..BASE
                },
            ),
            (
                LayoutPart::TierTableFold,
                EditorLayout {
                    tier_table_collapsed: true,
                    ..BASE
                },
            ),
        ] {
            assert_eq!(BASE.with_edit(part, shown), expected, "{part:?}");
        }
        assert_start_and_small_screen();

        let mut stored = AppSettings::default();
        shown.store(&mut stored);
        assert_eq!(stored.editor_dock_width, 700.0);
        assert_eq!(stored.editor_inspector_height, 310.0);
        assert!(stored.section_flags.editor_inspector_collapsed);
        assert!(stored.section_flags.editor_tier_table_collapsed);
        assert!(stored.layout_flags.editor_layout_touched);

        assert_eq!(
            EditorLayout::default(),
            EditorLayout::at_start(&AppSettings::default())
        );
    }

    /// The layout of a start from untouched and touched settings, and the small-screen one.
    fn assert_start_and_small_screen() {
        let mut settings = AppSettings::default();
        assert_eq!(EditorLayout::at_start(&settings), BASE);
        settings.editor_inspector_height = 500.0;
        assert_eq!(
            EditorLayout::at_start(&settings),
            EditorLayout {
                inspector_height: 500.0,
                ..BASE
            }
        );
        settings.layout_flags.editor_layout_touched = true;
        settings.editor_inspector_height = 310.0;
        settings.editor_dock_width = 620.0;
        assert_eq!(
            EditorLayout::at_start(&settings),
            EditorLayout {
                dock_width: 620.0,
                inspector_height: 310.0,
                ..BASE
            }
        );

        let folded_table = EditorLayout {
            tier_table_collapsed: true,
            ..BASE
        };
        for layout in [BASE, folded_table] {
            assert_eq!(
                layout.for_small_screen(),
                EditorLayout {
                    dock_width: 600.0,
                    inspector_collapsed: true,
                    ..layout
                }
            );
        }
    }

    /// Presses the left button at `x` of the middle of the window, moves it `by` and lets go.
    fn drag(ui: &MainWindow, x: f32, by: f32) {
        let window = ui.window();
        let position = LogicalPosition::new(x, 450.0);
        let to = LogicalPosition::new(x + by, 450.0);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerMoved { position: to });
        window.dispatch_event(WindowEvent::PointerReleased {
            position: to,
            button,
        });
        pump(0);
    }

    #[test]
    fn a_drag_starts_at_the_drawn_width() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            ui.window().set_size(LogicalSize::new(1700.0, 900.0));
            let editor = ui.global::<EditorModel>();
            editor.set_enabled(true);
            editor.set_has_design(true);
            ui.global::<LibraryModel>().set_panel_collapsed(false);
            ui.global::<ParametersModel>().invoke_show_panel(0);
            let told = Calls::<LayoutPart>::default();
            editor.on_layout_edited(told.sink());
            pump(0);

            // 914 of the 1000 px are drawn, so the bar's middle is at 759.
            editor.set_dock_width(1000.0);
            pump(0);
            assert_eq!(told.take(), [] as [LayoutPart; 0], "before the first drag");
            drag(&ui, 759.0, 20.0);
            assert!(
                (editor.get_dock_width() - 894.0).abs() < 1.0,
                "{}",
                editor.get_dock_width()
            );
            assert_eq!(told.take(), [LayoutPart::DockWidth]);

            // Against the widest: what is drawn stays, so the larger choice stays.
            editor.set_dock_width(1000.0);
            pump(0);
            drag(&ui, 759.0, -50.0);
            assert_eq!(editor.get_dock_width(), 1000.0);
            assert_eq!(told.take(), [] as [LayoutPart; 0]);

            editor.set_dock_width(620.0);
            pump(0);
            drag(&ui, 1053.0, 100.0);
            assert_eq!(editor.get_dock_width(), 600.0);
            assert_eq!(told.take(), [LayoutPart::DockWidth]);
        });
    }

    /// What the program sets itself is no choice of the cutter.
    #[test]
    fn an_untouched_start_stores_no_layout() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                .expect("the settings open");
            let store = Arc::new(store);
            let before = store.snapshot().settings;
            let ui = MainWindow::new().expect("the window");
            setup_editor_layout_callbacks(&ui, &store);
            apply_editor_layout_from_settings(&ui, &before);
            pump(0);
            let unchanged = || {
                let now = store.snapshot().settings;
                assert!(!now.layout_flags.editor_layout_touched);
                assert_eq!(EditorLayout::at_start(&now), EditorLayout::at_start(&before));
            };
            unchanged();

            ui.global::<EditorModel>().set_dock_width(700.0);
            pump(0);
            unchanged();
        });
    }

    #[test]
    fn only_a_reported_change_is_stored() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                .expect("the settings open");
            let store = Arc::new(store);
            let loaded = store.snapshot().settings;
            let ui = MainWindow::new().expect("the window");
            apply_editor_layout_from_settings(&ui, &loaded);
            setup_editor_layout_callbacks(&ui, &store);
            pump(0);
            let editor = ui.global::<EditorModel>();

            // What a clamp and a lesson do.
            editor.set_dock_width(700.0);
            editor.set_inspector_collapsed(true);
            pump(0);
            assert_eq!(store.snapshot().settings, loaded);
            assert!(!loaded.layout_flags.editor_layout_touched);

            editor.invoke_layout_edited(LayoutPart::DockWidth);
            let first = store.snapshot().settings;
            assert!(first.layout_flags.editor_layout_touched);
            assert_eq!(first.editor_dock_width, 700.0);
            assert_eq!(first.editor_inspector_height, 380.0);
            assert!(!first.section_flags.editor_inspector_collapsed);

            editor.invoke_layout_edited(LayoutPart::DockWidth);
            assert_eq!(store.snapshot().settings, first);

            editor.set_inspector_collapsed(false);
            editor.set_tier_table_collapsed(true);
            editor.invoke_layout_edited(LayoutPart::TierTableFold);
            let second = store.snapshot().settings;
            assert!(second.section_flags.editor_tier_table_collapsed);
            assert!(!second.section_flags.editor_inspector_collapsed);
        });
    }
}
