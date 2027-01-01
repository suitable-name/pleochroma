//! "Help for this screen": F1 and the palette's "Help for This Screen" open the manual at the
//! page for what the main window shows.
//!
//! The window has no single "focused panel" the program could ask, and a key press inside a
//! text field must not depend on which widget holds the focus. So the page follows what is
//! on screen: the outer tab and, on the Design place, the open side panel tab. A look tab (Stone,
//! Lighting, Render) opens its own page. The Tiers tab opens the page of the open inspector tab
//! while the editor's design is on the picture, and the viewing page while a library design or a
//! job view is (the Tiers tab then lists the design read-only); a folded panel opens the viewing
//! page too. The Optimize tab opens the page of Design Paths while it shows its Paths view.
//! [`context_topic`] is the whole rule, a pure function of those facts, so a test can pin it.
//! Anything it does not know opens the contents page, and so does a start whose library cannot
//! be opened: then only the banner is on screen.

use crate::gui::messages::MessageKind;
use slint::ComponentHandle;

use super::{open_topic, topics};
use crate::{
    EditorModel, HelpModel, LibrarySessionModel, MainWindow, ParametersModel, PathsModel,
    ViewportModel,
    gui::{show_toast, tutorial_events::raise},
};
use pleochroma_editor::guide::{InspectorTab, viewing_events as events};

/// What the editor's Optimize tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptimizeView {
    /// The optimizer itself.
    Search,
    /// The Paths view (`PathsModel.active`).
    Paths,
}

/// What the main window shows, as far as help is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    /// The place on screen: 0 Design, 1 Cutting Instructions, 2 Files & Downloads
    /// (`MainWindow.active_tab`).
    pub place: i32,
    /// Whether the picture shows the editor's design (`ViewportModel.view_owner == 1`), not a
    /// library design or a render job's view.
    pub editor_design_shown: bool,
    /// Whether the editor exists in this build and for this session (`EditorModel.enabled`).
    pub editor_enabled: bool,
    /// The editor's inspector tab, numbered as [`InspectorTab`] is
    /// (`EditorModel.inspector_tab`).
    pub inspector_tab: i32,
    /// The side panel's open tab while the panel is open (0 Tiers, 1 Stone, 2 Lighting &
    /// Environment, 3 Render & Output; `ParametersModel.panel_tab`), `None` while it is folded.
    pub panel_tab: Option<i32>,
    /// The library is not open: only the banner is on screen.
    pub library_blocked: bool,
    /// The view the Optimize tab shows.
    pub optimize_view: OptimizeView,
}

/// The manual page for `screen`.
#[must_use]
pub const fn context_topic(screen: Screen) -> &'static str {
    if screen.library_blocked {
        return topics::CONTENTS;
    }
    match screen.place {
        0 => match screen.panel_tab {
            Some(1) => topics::STONE_TAB,
            Some(2) => topics::LIGHTING_TAB,
            Some(3) => topics::RENDER_OUTPUT_TAB,
            Some(0) if screen.editor_design_shown && screen.editor_enabled => {
                match InspectorTab::from_index(screen.inspector_tab) {
                    Some(InspectorTab::Tier) => topics::TIER_FORM,
                    Some(InspectorTab::Preform) => topics::PREFORM_TAB,
                    Some(InspectorTab::Optimize) => match screen.optimize_view {
                        OptimizeView::Search => topics::OPTIMIZE_TAB,
                        OptimizeView::Paths => topics::DESIGN_PATHS,
                    },
                    Some(InspectorTab::History) => topics::HISTORY,
                    Some(InspectorTab::Stone) | None => topics::TIER_TABLE,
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
        place: ui.get_active_tab(),
        editor_design_shown: ui.global::<ViewportModel>().get_view_owner() == 1,
        editor_enabled: editor.get_enabled(),
        inspector_tab: editor.get_inspector_tab(),
        panel_tab: parameters.get_open().then(|| parameters.get_panel_tab()),
        library_blocked: ui.global::<LibrarySessionModel>().get_blocked(),
        optimize_view: if ui.global::<PathsModel>().get_active() {
            OptimizeView::Paths
        } else {
            OptimizeView::Search
        },
    }
}

/// Opens the help window at the page for what is on screen.
pub fn open_context_help(ui: &MainWindow) {
    let topic = context_topic(current_screen(ui));
    if let Err(message) = open_topic(ui, topic) {
        show_toast(ui, &message, MessageKind::Error);
    } else {
        // A tutorial step waits for the manual to open at the page for what is on screen.
        raise(ui, events::CONTEXT_HELP_OPENED);
    }
}

/// Registers the context-help callback used by the Help for This Screen command.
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
    use pleochroma_cut_ui_units::on_ui_thread;

    /// The Design place with the Tiers tab open and the editor's design on the picture.
    fn screen(place: i32, editor_design_shown: bool, inspector_tab: i32) -> Screen {
        Screen {
            place,
            editor_design_shown,
            editor_enabled: true,
            inspector_tab,
            panel_tab: Some(0),
            library_blocked: false,
            optimize_view: OptimizeView::Search,
        }
    }

    #[test]
    fn the_paths_view_opens_its_own_chapter() {
        let paths = |screen: Screen| {
            context_topic(Screen {
                optimize_view: OptimizeView::Paths,
                ..screen
            })
        };
        assert_eq!(topics::DESIGN_PATHS, "31-design-paths");
        assert_eq!(context_topic(screen(0, true, 2)), topics::OPTIMIZE_TAB);
        assert_eq!(paths(screen(0, true, 2)), topics::DESIGN_PATHS);
        assert_eq!(paths(screen(0, true, 0)), topics::TIER_FORM);
        assert_eq!(paths(screen(0, true, 4)), topics::HISTORY);
        assert_eq!(paths(screen(0, false, 2)), topics::LIVE_RENDER);
        let stone = Screen {
            panel_tab: Some(1),
            ..screen(0, true, 2)
        };
        assert_eq!(paths(stone), topics::STONE_TAB);
        let no_editor = Screen {
            editor_enabled: false,
            ..screen(0, true, 2)
        };
        assert_eq!(paths(no_editor), topics::LIVE_RENDER);
        assert_eq!(paths(screen(1, true, 2)), topics::CUTTING_TABLE);
    }

    #[test]
    fn the_screen_reads_whether_the_paths_view_shows() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            assert_eq!(current_screen(&ui).optimize_view, OptimizeView::Search);
            ui.global::<PathsModel>().set_active(true);
            assert_eq!(current_screen(&ui).optimize_view, OptimizeView::Paths);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_blocked_library_opens_the_contents_page() {
        for place in 0..=2 {
            for editor_design_shown in [true, false] {
                for panel_tab in [None, Some(0), Some(1), Some(2), Some(3)] {
                    let open = Screen {
                        panel_tab,
                        ..screen(place, editor_design_shown, 0)
                    };
                    let blocked = Screen {
                        library_blocked: true,
                        ..open
                    };
                    assert_eq!(context_topic(blocked), topics::CONTENTS, "{blocked:?}");
                    assert_ne!(context_topic(open), topics::CONTENTS, "{open:?}");
                }
            }
        }
    }

    #[test]
    fn the_screen_reads_whether_the_library_is_blocked() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            assert!(!current_screen(&ui).library_blocked);
            ui.global::<LibrarySessionModel>().set_blocked(true);
            assert!(current_screen(&ui).library_blocked);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn the_tiers_tab_follows_its_open_inspector_tab() {
        assert_eq!(context_topic(screen(0, true, 0)), topics::TIER_FORM);
        assert_eq!(context_topic(screen(0, true, 1)), topics::PREFORM_TAB);
        assert_eq!(context_topic(screen(0, true, 2)), topics::OPTIMIZE_TAB);
        assert_eq!(context_topic(screen(0, true, 3)), topics::TIER_TABLE);
        assert_eq!(context_topic(screen(0, true, 4)), topics::HISTORY);
        for no_tab in [5, 9, -1] {
            assert_eq!(context_topic(screen(0, true, no_tab)), topics::TIER_TABLE);
        }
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
    fn f1_on_the_cutting_instructions_opens_their_page() {
        for editor_design_shown in [true, false] {
            assert_eq!(
                context_topic(screen(1, editor_design_shown, 0)),
                topics::CUTTING_TABLE
            );
        }
        let target = topics::resolve(topics::CUTTING_TABLE).expect("a chapter of the manual");
        assert!(target.exact, "{} names no heading", topics::CUTTING_TABLE);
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
        let other_place = Screen {
            panel_tab: Some(2),
            ..screen(1, true, 0)
        };
        assert_eq!(context_topic(other_place), topics::CUTTING_TABLE);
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
        for place in 0..=3 {
            for editor_design_shown in [true, false] {
                for panel_tab in [None, Some(0), Some(1), Some(2), Some(3)] {
                    for inspector_tab in 0..=5 {
                        for optimize_view in [OptimizeView::Search, OptimizeView::Paths] {
                            let topic = context_topic(Screen {
                                panel_tab,
                                optimize_view,
                                ..screen(place, editor_design_shown, inspector_tab)
                            });
                            let target = topics::resolve(topic).expect("a chapter of the manual");
                            assert!(target.exact, "{topic} names no heading");
                        }
                    }
                }
            }
        }
    }
}
