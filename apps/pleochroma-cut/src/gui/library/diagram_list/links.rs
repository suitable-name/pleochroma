//! The two links of a library design: its web page and the link of an attached file.

use crate::{
    LibraryModel, MainWindow,
    gui::{
        external_links::open_external_url, library::detail::target::CommittedDetail,
        messages::MessageKind, show_toast,
    },
};
use slint::{ComponentHandle, SharedString};

/// What a press on the page's link says when the committed detail has another link.
const SELECTION_CHANGED: &str = "The selection changed. Select the design again.";
/// What a press on a file's "Open" says when the file is not listed any more.
const FILE_GONE: &str = "This file is no longer in the list. Select the design again.";

/// Registers `LibraryModel.open_diagram_url` and `LibraryModel.open_file_link`.
///
/// A link is catalogue data (a remote library can supply it), so it only ever goes through
/// `open_external_url`: http/https only, handed to the opener as a single argument and never
/// through a shell.
pub(super) fn setup_link_callbacks(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_open_diagram_url(move |url: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let link = CommittedDetail::page_link(&ui, &url);
            open_or_tell(&ui, link, SELECTION_CHANGED, open_external_url);
        });
    let ui_weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_open_file_link(move |id: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let link = CommittedDetail::file_link(&ui, &id);
            open_or_tell(&ui, link, FILE_GONE, open_external_url);
        });
}

/// Opens `link` with `open`. Without a link it says `gone`; a link that cannot be opened says
/// why.
fn open_or_tell(
    ui: &MainWindow,
    link: Option<SharedString>,
    gone: &str,
    open: impl FnOnce(&str) -> Result<(), String>,
) {
    let Some(link) = link else {
        show_toast(ui, gone, MessageKind::Warning);
        return;
    };
    if let Err(message) = open(&link) {
        show_toast(ui, &message, MessageKind::Error);
    }
}

#[cfg(test)]
mod tests {
    use super::{FILE_GONE, SELECTION_CHANGED, open_or_tell, setup_link_callbacks};
    use crate::{
        FileItem, LibraryModel, MainWindow, MessageModel,
        gui::{
            external_links::open_external_url,
            library::detail::{clear_current_detail_display, target::CommittedDetail},
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, SharedString};
    use std::cell::RefCell;

    const REFUSED: &str = "Refused to open a link that is not an http or https address.";

    /// The message `act` raised and its kind; `None` when it raised none.
    fn told(ui: &MainWindow, act: impl FnOnce()) -> Option<(String, String)> {
        ui.set_toast_visible(false);
        act();
        ui.get_toast_visible().then(|| {
            (
                ui.get_toast_message().to_string(),
                ui.global::<MessageModel>().get_kind().to_string(),
            )
        })
    }

    fn said(text: &str, kind: &str) -> (String, String) {
        (text.to_owned(), kind.to_owned())
    }

    #[test]
    fn a_press_on_open_opens_its_link_or_says_why() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let seen = RefCell::new(Vec::<String>::new());
            let link = "https://example.com/file.asc";
            let press = |link: Option<&str>, answer: Result<(), String>| {
                told(&ui, || {
                    open_or_tell(&ui, link.map(SharedString::from), FILE_GONE, |link: &str| {
                        seen.borrow_mut().push(link.to_owned());
                        answer
                    });
                })
            };

            assert_eq!(press(None, Ok(())), Some(said(FILE_GONE, "warning")));
            assert!(seen.borrow().is_empty());
            assert_eq!(press(Some(link), Ok(())), None);
            assert_eq!(*seen.borrow(), [link]);
            let denied = "Could not open https://example.com/file.asc: denied";
            assert_eq!(
                press(Some(link), Err(denied.to_owned())),
                Some(said(denied, "error"))
            );
            assert_eq!(
                told(&ui, || {
                    let empty = Some(SharedString::new());
                    open_or_tell(&ui, empty, FILE_GONE, open_external_url);
                }),
                Some(said(REFUSED, "error"))
            );
        });
    }

    #[test]
    fn no_press_on_open_ends_in_silence() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_link_callbacks(&ui);
            let file = FileItem {
                id: "11".into(),
                url: "file:///C:/x".into(),
                ..FileItem::default()
            };
            CommittedDetail::show_for_test(&ui, 7, "file:///C:/y", vec![file]);
            let library = ui.global::<LibraryModel>();
            let file_press = |id: &str| told(&ui, || library.invoke_open_file_link(id.into()));
            let page_press = |url: &str| told(&ui, || library.invoke_open_diagram_url(url.into()));

            assert_eq!(file_press("0"), Some(said(FILE_GONE, "warning")));
            assert_eq!(file_press("11"), Some(said(REFUSED, "error")));
            assert_eq!(
                page_press("https://other.example"),
                Some(said(SELECTION_CHANGED, "warning"))
            );
            assert_eq!(page_press("file:///C:/y"), Some(said(REFUSED, "error")));
            clear_current_detail_display(&ui);
            assert_eq!(
                page_press("file:///C:/y"),
                Some(said(SELECTION_CHANGED, "warning"))
            );
        });
    }
}
