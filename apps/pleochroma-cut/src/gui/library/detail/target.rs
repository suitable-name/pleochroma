//! A request and its committed record belong to a single window and library epoch.

use crate::{
    LibraryModel, MainWindow, RemoteWorkerModel,
    gui::library::{local::export_reason, row_write::RowRevision},
};
use pleochroma_vault::local::DesignFileKind;
use slint::{ComponentHandle, Model, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) struct DetailRequest {
    window: u64,
    source_epoch: i32,
    request: i32,
    pub(in crate::gui) entry_id: i64,
}

impl DetailRequest {
    /// Whether the cutter turned down the picture of this load, see [`decline_picture`].
    pub(super) fn picture_is_declined(self, ui: &MainWindow) -> bool {
        ui.global::<LibraryModel>().get_declined_detail_request() == self.request
    }

    pub(super) fn begin(ui: &MainWindow, entry_id: i64) -> Self {
        let asked = i32::try_from(entry_id).unwrap_or(-1);
        super::settle_rename_before(ui, asked);
        super::clear_detail(ui);
        let model = ui.global::<LibraryModel>();
        model.set_requested_entry_id(asked);
        Self::read(ui, entry_id)
    }

    fn read(ui: &MainWindow, entry_id: i64) -> Self {
        let model = ui.global::<LibraryModel>();
        Self {
            window: model.get_detail_loader_owner().parse().unwrap_or_default(),
            source_epoch: model.get_source_epoch(),
            request: model.get_detail_request(),
            entry_id,
        }
    }

    pub(super) const fn source_epoch(self) -> i32 {
        self.source_epoch
    }

    pub(in crate::gui) fn is_current(self, ui: &MainWindow) -> bool {
        let entry_id = ui.global::<LibraryModel>().get_requested_entry_id();
        entry_id >= 0 && self == Self::read(ui, i64::from(entry_id))
    }

    pub(super) fn install(self, ui: &MainWindow, revision: &str) {
        if !self.is_current(ui) {
            return;
        }
        let model = ui.global::<LibraryModel>();
        model.set_detail_revision(revision.into());
        model.set_selected_entry_id(model.get_requested_entry_id());
        let names: Vec<SharedString> = model
            .get_current_files()
            .iter()
            .map(|file| file.name)
            .collect();
        let remote = ui.global::<RemoteWorkerModel>().get_library_is_remote();
        let reason = |kind| {
            let names = names.iter().map(SharedString::as_str);
            SharedString::from(export_reason(names, kind, remote))
        };
        model.set_asc_export_reason(reason(DesignFileKind::Asc));
        model.set_gcs_export_reason(reason(DesignFileKind::Gcs));
    }
}

/// The cutter asked for the editor's design: the stone of the selected row, which may still be on
/// its way, stays off the picture. A later load has another request number, so the note ends by
/// itself.
pub(in crate::gui) fn decline_picture(ui: &MainWindow) {
    let model = ui.global::<LibraryModel>();
    model.set_declined_detail_request(model.get_detail_request());
}

pub(super) fn announce_install(ui: &MainWindow, id: i32) {
    crate::gui::tutorial_events::raise(
        ui,
        pleochroma_editor::guide::viewing_events::LIBRARY_DESIGN_SELECTED,
    );
    let model = ui.global::<LibraryModel>();
    if model.get_guide_load_on_commit() == id {
        model.set_guide_load_on_commit(-1);
        if !crate::gui::editor::planned_stone::detail_committed(ui, i64::from(id)) {
            ui.global::<crate::EditorModel>().invoke_load_selected();
        }
    } else if !crate::gui::editor::planned_stone::detail_committed(ui, i64::from(id)) {
        crate::gui::library::diagram_list::schedule_open_for_editing(ui, id);
    }
}

/// What an own edit of a library row changes in the detail pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui::library) enum PaneChange {
    Nothing,
    Title(String),
    Shape(String),
}

/// Brings the pane of the selected design to its row `after` an own edit. `false`: the design
/// has to be loaded again, and nothing was written.
pub(in crate::gui::library) fn follow_edit(
    ui: &MainWindow,
    change: &PaneChange,
    after: &RowRevision,
) -> bool {
    let model = ui.global::<LibraryModel>();
    let revision = local_revision(after.updated_at);
    // A mark or a tag leaves the stamp alone; a pane read after the edit holds it already.
    if *change == PaneChange::Nothing || model.get_detail_revision().as_str() == revision {
        return true;
    }
    let settled = model.get_detail_geometry_ready() || model.get_detail_geometry_failed();
    if picture_is_behind(change, settled, model.get_detail_geometry_measured()) {
        return false;
    }
    let mut detail = model.get_current_detail();
    match change {
        PaneChange::Nothing => return true,
        PaneChange::Title(title) => detail.title = title.as_str().into(),
        PaneChange::Shape(shape) => {
            let index = if shape.is_empty() {
                Some(-1)
            } else {
                model
                    .get_shape_picker_options()
                    .iter()
                    .position(|option| option.as_str() == shape)
                    .and_then(|index| i32::try_from(index).ok())
            };
            let Some(index) = index else {
                return false;
            };
            detail.shape = shape.as_str().into();
            model.set_shape_picker_current_index(index);
        }
    }
    model.set_current_detail(detail);
    model.set_detail_revision(revision.into());
    true
}

/// Whether the picture has to be made again: it is still being built from the row before, or a
/// stand-in stone, which is picked by the shape, got another one.
const fn picture_is_behind(change: &PaneChange, settled: bool, measured: bool) -> bool {
    !settled || (matches!(change, PaneChange::Shape(_)) && !measured)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui) struct CommittedDetail {
    pub(in crate::gui) request: DetailRequest,
    pub(in crate::gui) revision: SharedString,
    pub(in crate::gui) url: SharedString,
}

impl CommittedDetail {
    pub(in crate::gui) fn capture(ui: &MainWindow) -> Option<Self> {
        let model = ui.global::<LibraryModel>();
        let selected = model.get_selected_entry_id();
        let detail = model.get_current_detail();
        let revision = model.get_detail_revision();
        if selected < 0 || selected != detail.id || revision.is_empty() {
            return None;
        }
        let request = DetailRequest::read(ui, i64::from(selected));
        request.is_current(ui).then_some(Self {
            request,
            revision,
            url: detail.url,
        })
    }

    pub(in crate::gui) fn is_current(&self, ui: &MainWindow) -> bool {
        Self::capture(ui).as_ref() == Some(self)
    }

    /// The number and the name of the committed detail's listed file with this `id`; `None` when
    /// no detail is committed, no file is listed with the id, or the id is no number.
    pub(in crate::gui) fn file(ui: &MainWindow, id: &str) -> Option<(i64, SharedString)> {
        Self::capture(ui)?;
        let number = id.parse().ok()?;
        let file = ui
            .global::<LibraryModel>()
            .get_current_files()
            .iter()
            .find(|file| file.id.as_str() == id)?;
        Some((number, file.name))
    }

    /// The link of the committed detail's file `id`; `None` when no detail is committed or it has
    /// no such file. A file without a link gives an empty text.
    pub(in crate::gui) fn file_link(ui: &MainWindow, id: &str) -> Option<SharedString> {
        Self::capture(ui)?;
        ui.global::<LibraryModel>()
            .get_current_files()
            .iter()
            .find(|file| file.id.as_str() == id)
            .map(|file| file.url)
    }

    /// The link of the committed detail's web page, when `asked` is that link; else `None`.
    pub(in crate::gui) fn page_link(ui: &MainWindow, asked: &str) -> Option<SharedString> {
        Self::capture(ui)
            .map(|detail| detail.url)
            .filter(|page| page.as_str() == asked)
    }
}

#[cfg(test)]
impl CommittedDetail {
    /// Shows the local design `entry_id` with `files` in the pane, committed at revision 5.
    pub(in crate::gui) fn show_for_test(
        ui: &MainWindow,
        entry_id: i32,
        url: &str,
        files: Vec<crate::FileItem>,
    ) {
        let model = ui.global::<LibraryModel>();
        model.set_selected_entry_id(entry_id);
        model.set_requested_entry_id(entry_id);
        model.set_current_files(slint::ModelRc::new(slint::VecModel::from(files)));
        model.set_current_detail(crate::DiagramDetailData {
            id: entry_id,
            url: url.into(),
            is_local: true,
            ..crate::DiagramDetailData::default()
        });
        model.set_detail_revision("5".into());
    }

    /// A committed detail of `entry_id` at `revision` and `url`, for tests of the guarded writes.
    pub(in crate::gui) fn for_test(entry_id: i64, revision: &str, url: &str) -> Self {
        Self {
            request: DetailRequest {
                window: 1,
                source_epoch: 0,
                request: 1,
                entry_id,
            },
            revision: revision.into(),
            url: url.into(),
        }
    }

    /// The same record id and revision, committed in another library source epoch.
    pub(in crate::gui) fn in_source_epoch(mut self, source_epoch: i32) -> Self {
        self.request.source_epoch = source_epoch;
        self
    }
}

pub(in crate::gui) fn local_revision(revision: Option<i64>) -> String {
    // NULL is a supported legacy revision and is checked as an exact Option<i64>.
    revision.map_or_else(|| "legacy-null".to_owned(), |revision| revision.to_string())
}

pub(in crate::gui) fn remote_revision(revision: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64);
    for byte in revision {
        write!(text, "{byte:02x}").expect("writing to a String succeeds");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{CommittedDetail, DetailRequest, decline_picture};
    use crate::{
        FileItem, LibraryModel, MainWindow, RemoteWorkerModel,
        gui::library::detail::clear_current_detail_display,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, ModelRc, VecModel};

    #[test]
    fn a_declined_picture_belongs_to_one_load_of_one_window() {
        on_ui_thread(|| {
            let first = MainWindow::new().expect("the window is built");
            let second = MainWindow::new().expect("the window is built");
            let model = first.global::<LibraryModel>();
            assert_eq!(model.get_declined_detail_request(), -1);
            let a = DetailRequest::begin(&first, 7);
            let b = DetailRequest::begin(&second, 7);
            assert!(!a.picture_is_declined(&first));
            assert!(!b.picture_is_declined(&second));

            decline_picture(&first);
            assert!(a.picture_is_declined(&first));
            assert!(!b.picture_is_declined(&second));
            assert_eq!(
                model.get_declined_detail_request(),
                model.get_detail_request()
            );
            a.install(&first, "1");
            assert!(a.picture_is_declined(&first));

            let declined = model.get_declined_detail_request();
            let again = DetailRequest::begin(&first, 7);
            assert!(!again.picture_is_declined(&first));
            assert_eq!(model.get_declined_detail_request(), declined);
        });
    }

    #[test]
    fn a_committed_detail_says_what_can_be_exported() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            ui.global::<RemoteWorkerModel>().set_library_is_remote(true);
            let model = ui.global::<LibraryModel>();
            let set_files = |names: &[&str]| {
                let files: Vec<FileItem> = names
                    .iter()
                    .map(|&name| FileItem {
                        name: name.into(),
                        ..FileItem::default()
                    })
                    .collect();
                model.set_current_files(ModelRc::new(VecModel::from(files)));
            };
            let reasons = || {
                (
                    model.get_asc_export_reason().to_string(),
                    model.get_gcs_export_reason().to_string(),
                )
            };
            let refused = |kind: &str| {
                format!(
                    "This remote design has no {kind} file of its own. A new one can be made \
                     only from a design in the local library."
                )
            };
            let none = (String::new(), String::new());
            let install = |names: &[&str]| {
                let request = DetailRequest::begin(&ui, 7);
                model.set_detail_frosted_tiers(2);
                set_files(names);
                request.install(&ui, "1");
            };

            install(&["round.gem"]);
            assert_eq!(reasons(), (refused(".asc"), refused(".gcs")));
            assert_eq!(model.get_detail_frosted_tiers(), 2);

            install(&["round.asc", "round.gcs"]);
            assert_eq!(reasons(), none);

            let old = DetailRequest::begin(&ui, 7);
            DetailRequest::begin(&ui, 8);
            set_files(&["round.gem"]);
            old.install(&ui, "1");
            assert_eq!(reasons(), none);

            install(&["round.gem"]);
            clear_current_detail_display(&ui);
            assert_eq!(reasons(), none);
            assert_eq!(model.get_detail_frosted_tiers(), 0);
        });
    }

    #[test]
    fn a_file_link_is_the_files_own_and_not_the_pages() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let file = |id: &str, name: &str, url: &str| FileItem {
                id: id.into(),
                name: name.into(),
                url: url.into(),
                size_str: "1.0 KB".into(),
            };
            let files = || {
                vec![
                    file("11", "a.asc", "https://example.com/file.asc"),
                    file("12", "b.pdf", ""),
                ]
            };
            CommittedDetail::show_for_test(&ui, 7, "https://example.com/page", files());

            assert_eq!(
                CommittedDetail::file_link(&ui, "11"),
                Some("https://example.com/file.asc".into())
            );
            assert_eq!(CommittedDetail::file_link(&ui, "12"), Some("".into()));
            assert_eq!(CommittedDetail::file_link(&ui, "0"), None);
            assert_eq!(
                CommittedDetail::page_link(&ui, "https://example.com/page"),
                Some("https://example.com/page".into())
            );
            assert_eq!(
                CommittedDetail::page_link(&ui, "https://example.com/file.asc"),
                None
            );

            clear_current_detail_display(&ui);
            ui.global::<LibraryModel>()
                .set_current_files(ModelRc::new(VecModel::from(files())));
            assert_eq!(CommittedDetail::file_link(&ui, "11"), None);
            assert_eq!(CommittedDetail::page_link(&ui, "https://example.com/page"), None);
        });
    }
}
