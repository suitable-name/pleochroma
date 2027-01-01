//! Which place shows the color editor, what the interrupted ones held, and the plain decisions
//! about both.

use pleochroma_editor::HistoryDesignId;
use slint::ComponentHandle as _;

use super::{TARGET_DIALOG, TARGET_VIEW};
use pleochroma_editor::lch_color::MATERIAL_CHANGED;
use crate::{BodyColorEditorModel, ColorEditorHost, MainWindow, gui::window_local::window_local};

/// Which host shows the editor, and what the interrupted ones held, the newest last.
#[derive(Debug)]
pub(super) struct Hosts<S> {
    shown: Option<ColorEditorHost>,
    waiting: Vec<(ColorEditorHost, S)>,
}

impl<S> Default for Hosts<S> {
    fn default() -> Self {
        Self {
            shown: None,
            waiting: Vec::new(),
        }
    }
}

/// What a close came to: not open; it was waiting and is forgotten; it was shown, and the host
/// in it comes back.
#[derive(Debug, PartialEq)]
pub(super) enum Closed<S> {
    /// The host had no editor.
    NotOpen,
    /// The host's editor was waiting behind another one.
    Waiting,
    /// The shown editor closed; the host that waited last is shown again, with what it held.
    Shown(Option<(ColorEditorHost, S)>),
}

impl<S> Hosts<S> {
    /// Shows `host`'s editor. Another shown host waits with what `held` gives.
    pub(super) fn open(&mut self, host: ColorEditorHost, held: impl FnOnce() -> S) {
        self.waiting.retain(|(waiting, _)| *waiting != host);
        if let Some(shown) = self.shown.filter(|shown| *shown != host) {
            self.waiting.push((shown, held()));
        }
        self.shown = Some(host);
    }

    /// Closes `host`'s editor.
    pub(super) fn close(&mut self, host: ColorEditorHost) -> Closed<S> {
        if self.shown == Some(host) {
            let next = self.waiting.pop();
            self.shown = next.as_ref().map(|(host, _)| *host);
            return Closed::Shown(next);
        }
        let before = self.waiting.len();
        self.waiting.retain(|(waiting, _)| *waiting != host);
        if self.waiting.len() < before {
            Closed::Waiting
        } else {
            Closed::NotOpen
        }
    }

    /// The host that shows the editor now.
    pub(super) const fn shown(&self) -> Option<ColorEditorHost> {
        self.shown
    }
}

/// The `target` number a host edits: 0 the design, 1 the dialog, 2 the view-only color.
pub(super) const fn target_of(host: ColorEditorHost, picture_edits_design: bool) -> i32 {
    match host {
        ColorEditorHost::MaterialDialog => TARGET_DIALOG,
        ColorEditorHost::Picture if !picture_edits_design => TARGET_VIEW,
        _ => 0,
    }
}

/// What a press on the design came to: rows of another material (`foreign`) are refused with the
/// sentence for a changed material, else the edit's own answer.
pub(super) fn press_answer(foreign: bool, edit: Result<(), String>) -> Result<(), String> {
    if foreign {
        Err(MATERIAL_CHANGED.to_owned())
    } else {
        edit
    }
}

/// The hosts whose color is gone when the design belongs to another document.
pub(super) const fn hosts_without_subject(shown_target: i32) -> &'static [ColorEditorHost] {
    if shown_target == 0 {
        &[ColorEditorHost::StoneTab, ColorEditorHost::Picture]
    } else {
        &[ColorEditorHost::StoneTab]
    }
}

window_local! {
    /// The document the color editor last saw, to tell another design from an edit.
    static DOCUMENT: Option<HistoryDesignId>, holds: |_| false;
}

/// The open design moved to `design`: when it belongs to another document, the editors of the
/// old one close.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow, design: &HistoryDesignId) {
    let old = DOCUMENT.with_mut(|held| held.replace(design.clone()));
    if old.is_some_and(|old| !old.same_document(design)) {
        let model = ui.global::<BodyColorEditorModel>();
        for host in hosts_without_subject(model.get_target()) {
            model.invoke_close_requested(*host);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::window_local;
    use ColorEditorHost::{MaterialDialog, Picture, StoneTab};
    use pleochroma_cut_core::Edit;
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_editor::EditorSession;

    #[test]
    fn an_interrupted_editor_waits_and_comes_back() {
        let mut hosts = Hosts::<&str>::default();
        hosts.open(StoneTab, || "stone");
        hosts.open(MaterialDialog, || "stone");
        assert_eq!(hosts.shown(), Some(MaterialDialog));
        assert_eq!(
            hosts.close(MaterialDialog),
            Closed::Shown(Some((StoneTab, "stone")))
        );
        assert_eq!(hosts.shown(), Some(StoneTab));
        assert_eq!(hosts.close(StoneTab), Closed::Shown(None));
        assert_eq!(hosts.shown(), None);

        let mut hosts = Hosts::<&str>::default();
        hosts.open(StoneTab, || "stone");
        hosts.open(MaterialDialog, || "stone");
        assert_eq!(hosts.close(StoneTab), Closed::Waiting);
        assert_eq!(hosts.close(MaterialDialog), Closed::Shown(None));

        let mut hosts = Hosts::<&str>::default();
        hosts.open(StoneTab, || panic!("nothing was shown"));
        hosts.open(StoneTab, || panic!("the same host"));
        assert_eq!(hosts.close(StoneTab), Closed::Shown(None));

        let mut hosts = Hosts::<&str>::default();
        hosts.open(StoneTab, || "");
        hosts.open(Picture, || "stone");
        hosts.open(MaterialDialog, || "picture");
        assert_eq!(
            hosts.close(MaterialDialog),
            Closed::Shown(Some((Picture, "picture")))
        );
        assert_eq!(
            hosts.close(Picture),
            Closed::Shown(Some((StoneTab, "stone")))
        );

        let mut hosts = Hosts::<&str>::default();
        hosts.open(StoneTab, || "");
        hosts.open(MaterialDialog, || "stone");
        hosts.open(StoneTab, || "dialog");
        assert_eq!(
            hosts.close(StoneTab),
            Closed::Shown(Some((MaterialDialog, "dialog")))
        );
        assert_eq!(hosts.close(MaterialDialog), Closed::Shown(None));

        assert_eq!(Hosts::<&str>::default().close(Picture), Closed::NotOpen);
    }

    #[test]
    fn each_host_has_its_target_and_loses_it_with_the_design() {
        for (host, edits_design, target) in [
            (StoneTab, false, 0),
            (StoneTab, true, 0),
            (MaterialDialog, true, TARGET_DIALOG),
            (Picture, true, 0),
            (Picture, false, TARGET_VIEW),
            (ColorEditorHost::None, false, 0),
        ] {
            assert_eq!(target_of(host, edits_design), target, "{host:?}");
        }
        assert_eq!(hosts_without_subject(0), [StoneTab, Picture]);
        assert_eq!(hosts_without_subject(TARGET_DIALOG), [StoneTab]);
        assert_eq!(hosts_without_subject(TARGET_VIEW), [StoneTab]);

        let refused = || Err(MATERIAL_CHANGED.to_owned());
        assert_eq!(press_answer(false, Ok(())), Ok(()));
        assert_eq!(
            press_answer(false, Err("busy".into())),
            Err("busy".to_owned())
        );
        assert_eq!(press_answer(true, Ok(())), refused());
        assert_eq!(press_answer(true, Err("busy".into())), refused());
    }

    #[test]
    fn a_replaced_document_closes_the_design_editors() {
        on_ui_thread(|| {
            window_local::release_all();
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<BodyColorEditorModel>();
            let closed = Calls::<ColorEditorHost>::default();
            let sink = closed.sink();
            model.on_close_requested(sink);

            let mut session = EditorSession::fresh();
            let first = session.current_design_id();
            session
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(6.0),
                })
                .expect("the width applies");
            let edited = session.current_design_id();
            let other = EditorSession::fresh().current_design_id();

            design_moved(&ui, &first);
            assert_eq!(closed.take(), []);
            design_moved(&ui, &edited);
            assert_eq!(closed.take(), []);
            design_moved(&ui, &other);
            assert_eq!(closed.take(), [StoneTab, Picture]);
            design_moved(&ui, &other);
            assert_eq!(closed.take(), []);
            model.set_target(TARGET_VIEW);
            design_moved(&ui, &first);
            assert_eq!(closed.take(), [StoneTab]);
            window_local::release_all();
        });
    }
}
