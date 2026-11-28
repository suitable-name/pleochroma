//! "Help for this screen": F1 and the palette's "Help for This Screen" open the manual at the
//! page for what the main window shows.
//!
//! The window has no single "focused panel" the program could ask, and a key press inside a
//! text field must not depend on which widget holds the focus. So the page follows what is
//! on screen: the outer tab and, on the Design place, the open side panel tab. A look tab (Stone,
//! Lighting, Render) opens its own page. The Tiers tab opens the page of the open inspector tab
//! while the editor's design is on the picture, and the viewing page while a library design or a
//! job view is (the Tiers tab then lists the design read-only); a folded panel opens the viewing
//! page too. [`context_topic`] is the whole rule, a pure function of those facts, so a test can
//! pin it. Anything it does not know opens the contents page.

use slint::ComponentHandle;

use super::{open_topic, topics};
use crate::{EditorModel, HelpModel, MainWindow, ParametersModel, ViewportModel, gui::show_toast};

/// What the main window shows, as far as help is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    /// The outer tab: 0 the Design place, 1 Cutting Instructions, 2 Files & Downloads
    /// (`MainWindow.active_tab`).
    pub library_tab: i32,
    /// Whether the picture shows the editor's design (`ViewportModel.view_owner == 1`), not a
    /// library design or a render job's view.
    pub editor_design_shown: bool,
    /// Whether the editor exists in this build and for this session (`EditorModel.enabled`).
    pub editor_enabled: bool,
    /// The editor's inspector tab: 0 Tier, 1 Preform, 2 Optimize, 3 Schedule, 4 History
    /// (`EditorModel.inspector_tab`).
    pub inspector_tab: i32,
    /// The side panel's open tab while the panel is open (0 Tiers, 1 Stone, 2 Lighting &
    /// Environment, 3 Render & Output; `ParametersModel.panel_tab`), `None` while it is folded.
    pub panel_tab: Option<i32>,
}

/// The manual page for `screen`.
#[must_use]
pub const fn context_topic(screen: Screen) -> &'static str {
    match screen.library_tab {
        0 => match screen.panel_tab {
            Some(1) => topics::STONE_TAB,
            Some(2) => topics::LIGHTING_TAB,
            Some(3) => topics::RENDER_OUTPUT_TAB,
            Some(0) if screen.editor_design_shown && screen.editor_enabled => {
                match screen.inspector_tab {
                    0 => topics::TIER_FORM,
                    1 => topics::PREFORM_TAB,
                    2 => topics::OPTIMIZE_TAB,
                    3 => topics::SCHEDULE_TAB,
                    4 => topics::HISTORY,
                    _ => topics::TIER_TABLE,
                }
            }
            _ => topics::LIVE_RENDER,
        },
        1 => topics::CUTTING_TABLE,
        2 => topics::LIBRARY_DETAILS,
        _ => topics::CONTENTS,
    }
}

/// What the window shows right now.
fn current_screen(ui: &MainWindow) -> Screen {
    let editor = ui.global::<EditorModel>();
    let parameters = ui.global::<ParametersModel>();
    Screen {
        library_tab: ui.get_active_tab(),
        editor_design_shown: ui.global::<ViewportModel>().get_view_owner() == 1,
        editor_enabled: editor.get_enabled(),
        inspector_tab: editor.get_inspector_tab(),
        panel_tab: parameters.get_open().then(|| parameters.get_panel_tab()),
    }
}

/// Opens the help window at the page for what is on screen.
pub fn open_context_help(ui: &MainWindow) {
    let topic = context_topic(current_screen(ui));
    if let Err(message) = open_topic(ui, topic) {
        show_toast(ui, &message, "error");
    }
}

/// Registers `HelpModel.open_context_help` (the F1 key of `app.slint`).
pub fn setup_context_help(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.global::<HelpModel>().on_open_context_help(move || {
        if let Some(ui) = weak.upgrade() {
            open_context_help(&ui);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Design place with the Tiers tab open and the editor's design on the picture.
    fn screen(library_tab: i32, editor_design_shown: bool, inspector_tab: i32) -> Screen {
        Screen {
            library_tab,
            editor_design_shown,
            editor_enabled: true,
            inspector_tab,
            panel_tab: Some(0),
        }
    }

    #[test]
    fn the_tiers_tab_follows_its_open_inspector_tab() {
        assert_eq!(context_topic(screen(0, true, 0)), topics::TIER_FORM);
        assert_eq!(context_topic(screen(0, true, 1)), topics::PREFORM_TAB);
        assert_eq!(context_topic(screen(0, true, 2)), topics::OPTIMIZE_TAB);
        assert_eq!(context_topic(screen(0, true, 3)), topics::SCHEDULE_TAB);
        assert_eq!(context_topic(screen(0, true, 4)), topics::HISTORY);
        assert_eq!(context_topic(screen(0, true, 9)), topics::TIER_TABLE);
    }

    #[test]
    fn a_library_design_or_job_view_on_the_picture_opens_the_viewing_page() {
        assert_eq!(context_topic(screen(0, false, 0)), topics::LIVE_RENDER);
        assert_eq!(context_topic(screen(0, false, 4)), topics::LIVE_RENDER);
        let folded = Screen {
            panel_tab: None,
            ..screen(0, true, 2)
        };
        assert_eq!(context_topic(folded), topics::LIVE_RENDER);
    }

    #[test]
    fn the_other_outer_tabs_have_their_own_pages() {
        assert_eq!(context_topic(screen(1, true, 0)), topics::CUTTING_TABLE);
        assert_eq!(context_topic(screen(2, false, 0)), topics::LIBRARY_DETAILS);
    }

    #[test]
    fn an_open_look_tab_opens_its_own_page_whoever_owns_the_picture() {
        for editor_design_shown in [true, false] {
            let with_panel = |tab| Screen {
                panel_tab: Some(tab),
                ..screen(0, editor_design_shown, 0)
            };
            assert_eq!(context_topic(with_panel(1)), topics::STONE_TAB);
            assert_eq!(context_topic(with_panel(2)), topics::LIGHTING_TAB);
            assert_eq!(context_topic(with_panel(3)), topics::RENDER_OUTPUT_TAB);
            assert_eq!(context_topic(with_panel(9)), topics::LIVE_RENDER);
        }
        let other_library_tab = Screen {
            panel_tab: Some(2),
            ..screen(1, true, 0)
        };
        assert_eq!(context_topic(other_library_tab), topics::CUTTING_TABLE);
    }

    #[test]
    fn a_build_without_the_editor_never_opens_the_editor_pages() {
        let no_editor = Screen {
            editor_enabled: false,
            ..screen(0, true, 2)
        };
        assert_eq!(context_topic(no_editor), topics::LIVE_RENDER);
    }

    #[test]
    fn an_unknown_tab_opens_the_contents() {
        assert_eq!(context_topic(screen(7, true, 0)), topics::CONTENTS);
        assert_eq!(context_topic(screen(-1, true, 0)), topics::CONTENTS);
    }

    #[test]
    fn every_page_it_can_pick_resolves_in_the_manual() {
        for library_tab in 0..=3 {
            for editor_design_shown in [true, false] {
                for panel_tab in [None, Some(0), Some(1), Some(2), Some(3)] {
                    for inspector_tab in 0..=5 {
                        let topic = context_topic(Screen {
                            panel_tab,
                            ..screen(library_tab, editor_design_shown, inspector_tab)
                        });
                        let target = topics::resolve(topic).expect("a chapter of the manual");
                        assert!(target.exact, "{topic} names no heading");
                    }
                }
            }
        }
    }
}
