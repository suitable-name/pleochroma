//! Each library operation owns one status line. The header shows the first non-empty line, so
//! the error of a search, a detail load, an import or export, or the start-up load never replaces
//! or clears another's. The notice about what the filter ranges leave out has a slot of its own
//! and follows the start-up line. No other module writes `LibraryModel.status_message`.

use crate::{LibraryModel, MainWindow};
use pleochroma_vault::model::damaged::left_out_notice;
use slint::ComponentHandle;
#[cfg(test)]
use slint::SharedString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum StatusOwner {
    /// The first load of a library source's options and list.
    Bootstrap,
    /// Resolving the filtered set for a regeneration.
    FilteredSet,
    /// The detail of the selected design, including exporting one of its attachments.
    Detail,
    /// An import or export of designs.
    Transfer,
}

/// What the library list's own request has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui) enum ListState {
    /// The request runs and can take a while.
    Searching,
    /// The list shows the answer; `ignored_filters` tilt filters could not be used.
    /// `marks_lost`: the tags or the planner marks of its designs could not be read.
    Shown {
        ignored_filters: usize,
        marks_lost: bool,
    },
    /// There is no answer, and why.
    Failed(String),
}

impl ListState {
    fn line(&self) -> String {
        match self {
            Self::Searching => "Searching...".to_owned(),
            Self::Shown {
                ignored_filters,
                marks_lost,
            } => {
                let ignored = match ignored_filters {
                    0 => None,
                    1 => Some(
                        "1 tilt filter has a tilt radius that cannot be used and is ignored."
                            .to_owned(),
                    ),
                    n => Some(format!(
                        "{n} tilt filters have a tilt radius that cannot be used and are \
                         ignored."
                    )),
                };
                let lost = marks_lost.then(|| {
                    "The tags and planner marks of the designs could not be read.".to_owned()
                });
                ignored.into_iter().chain(lost).collect::<Vec<_>>().join(" ")
            }
            Self::Failed(sentence) => sentence.clone(),
        }
    }
}

/// The five lines, shown in the order filtered set, list, detail, transfer, start-up, and the
/// notice about the filter ranges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::gui) struct StatusLines {
    bootstrap: String,
    filtered_set: String,
    list: String,
    detail: String,
    transfer: String,
    range_notice: String,
}

impl StatusLines {
    const fn line_mut(&mut self, owner: StatusOwner) -> &mut String {
        match owner {
            StatusOwner::Bootstrap => &mut self.bootstrap,
            StatusOwner::FilteredSet => &mut self.filtered_set,
            StatusOwner::Detail => &mut self.detail,
            StatusOwner::Transfer => &mut self.transfer,
        }
    }

    #[cfg(test)]
    pub(in crate::gui) fn line(&self, owner: StatusOwner) -> &str {
        match owner {
            StatusOwner::Bootstrap => &self.bootstrap,
            StatusOwner::FilteredSet => &self.filtered_set,
            StatusOwner::Detail => &self.detail,
            StatusOwner::Transfer => &self.transfer,
        }
    }

    /// The line of the list's own request.
    #[cfg(test)]
    pub(in crate::gui) fn list(&self) -> &str {
        &self.list
    }

    /// States the whole line of the list's request, whatever stood there.
    pub(in crate::gui) fn set_list_state(&mut self, state: &ListState) {
        self.list = state.line();
    }

    /// Sets `owner`'s line. Another operation's line is untouched.
    pub(in crate::gui) fn set(&mut self, owner: StatusOwner, text: impl AsRef<str>) {
        text.as_ref().clone_into(self.line_mut(owner));
    }

    /// Empties `owner`'s line.
    pub(in crate::gui) fn clear(&mut self, owner: StatusOwner) {
        self.line_mut(owner).clear();
    }

    /// Keeps the notice that the filter ranges leave `rows` out and that the attributes
    /// `unusable` have no usable scale, in place of an earlier one; with neither there is no
    /// notice.
    pub(in crate::gui) fn set_range_notice<T: std::fmt::Display>(
        &mut self,
        rows: &[T],
        unusable: &[&str],
    ) {
        let scale = (!unusable.is_empty()).then(|| {
            format!(
                "No usable range for {}: the old scale stays.",
                unusable.join(", ")
            )
        });
        let sentences: Vec<String> = left_out_notice(rows).into_iter().chain(scale).collect();
        self.range_notice = sentences.join(" ");
    }

    /// Puts what the filter ranges leave out in front of the notice that is there.
    fn add_left_out<T: std::fmt::Display>(&mut self, rows: &[T]) {
        let old = std::mem::take(&mut self.range_notice);
        let sentences: Vec<String> = left_out_notice(rows)
            .into_iter()
            .chain((!old.is_empty()).then_some(old))
            .collect();
        self.range_notice = sentences.join(" ");
    }

    /// The line the header shows: the first non-empty one of filtered set, list, detail and
    /// transfer, else the start-up line followed by the notice about the ranges.
    pub(in crate::gui) fn visible(&self) -> String {
        if let Some(line) = [&self.filtered_set, &self.list, &self.detail, &self.transfer]
            .into_iter()
            .find(|line| !line.is_empty())
        {
            return line.clone();
        }
        match (self.bootstrap.is_empty(), self.range_notice.is_empty()) {
            (false, false) => format!("{} {}", self.bootstrap, self.range_notice),
            (false, true) => self.bootstrap.clone(),
            (true, _) => self.range_notice.clone(),
        }
    }

    fn read(ui: &MainWindow) -> Self {
        let model = ui.global::<LibraryModel>();
        Self {
            bootstrap: model.get_bootstrap_status().into(),
            filtered_set: model.get_filtered_set_status().into(),
            list: model.get_list_status().into(),
            detail: model.get_detail_status().into(),
            transfer: model.get_transfer_status().into(),
            range_notice: model.get_range_notice().into(),
        }
    }

    fn publish(&self, ui: &MainWindow) {
        let model = ui.global::<LibraryModel>();
        model.set_bootstrap_status(self.bootstrap.as_str().into());
        model.set_filtered_set_status(self.filtered_set.as_str().into());
        model.set_list_status(self.list.as_str().into());
        model.set_detail_status(self.detail.as_str().into());
        model.set_transfer_status(self.transfer.as_str().into());
        model.set_range_notice(self.range_notice.as_str().into());
        model.set_status_message(self.visible().into());
    }
}

/// Runs `change` on the window's lines and publishes only when it changed something, so a no-op
/// (clearing an empty line) never rewrites the header.
pub(in crate::gui) fn update<R>(ui: &MainWindow, change: impl FnOnce(&mut StatusLines) -> R) -> R {
    let mut lines = StatusLines::read(ui);
    let (result, differs) = changed(&mut lines, change);
    if differs {
        lines.publish(ui);
    }
    result
}

/// Runs `change` on `lines`: its result, and whether it changed them.
fn changed<R>(lines: &mut StatusLines, change: impl FnOnce(&mut StatusLines) -> R) -> (R, bool) {
    let before = lines.clone();
    let result = change(lines);
    let differs = *lines != before;
    (result, differs)
}

/// States what the list's request has to say. Only whoever starts, lands or refuses that request
/// calls this.
pub(in crate::gui) fn set_list(ui: &MainWindow, state: &ListState) {
    update(ui, |lines| lines.set_list_state(state));
    ui.global::<LibraryModel>()
        .set_searching(matches!(state, ListState::Searching));
}

/// The load of the library runs and asks for the list when it lands. Its own line says so.
pub(in crate::gui) fn expect_list(ui: &MainWindow) {
    ui.global::<LibraryModel>().set_searching(true);
}

/// Adds what the filter ranges leave out to the notice about the ranges
/// ([`StatusLines::add_left_out`]).
pub(in crate::gui) fn show_left_out<T: std::fmt::Display>(ui: &MainWindow, rows: &[T]) {
    update(ui, |lines| lines.add_left_out(rows));
}

/// The text `owner` currently holds, whether or not it is the one on screen.
#[cfg(test)]
pub(in crate::gui) fn get(ui: &MainWindow, owner: StatusOwner) -> SharedString {
    StatusLines::read(ui).line(owner).into()
}

/// Sets `owner`'s line. Another operation's line is untouched.
pub(in crate::gui) fn set(ui: &MainWindow, owner: StatusOwner, text: impl AsRef<str>) {
    update(ui, |lines| lines.set(owner, text));
}

/// Empties `owner`'s line. An already empty line changes nothing.
pub(in crate::gui) fn clear(ui: &MainWindow, owner: StatusOwner) {
    update(ui, |lines| lines.clear(owner));
}

/// Says after the start-up line what the filter ranges leave out
/// ([`StatusLines::set_range_notice`]).
pub(in crate::gui) fn show_range_notice<T: std::fmt::Display>(
    ui: &MainWindow,
    rows: &[T],
    unusable: &[&str],
) {
    update(ui, |lines| lines.set_range_notice(rows, unusable));
}

/// Empties every line, for a new library source.
pub(in crate::gui) fn clear_all(ui: &MainWindow) {
    StatusLines::default().publish(ui);
    ui.global::<LibraryModel>().set_searching(false);
}

#[cfg(test)]
mod tests {
    use super::{ListState, StatusLines, StatusOwner, changed, clear_all, show_range_notice};
    use crate::{LibraryModel, MainWindow};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    /// A shown answer whose marks were read.
    const fn shown(ignored_filters: usize) -> ListState {
        ListState::Shown {
            ignored_filters,
            marks_lost: false,
        }
    }

    /// The state of the load and the notice about the ranges are two facts in two slots, shown
    /// as one line.
    #[test]
    fn the_range_notice_and_the_load_end_are_told_apart() {
        const NOTICE: &str =
            "Incomplete: 1 damaged row is left out (design 5, the volume value).";
        let rows = ["design 5, the volume value"];
        let mut lines = StatusLines::default();
        lines.set(StatusOwner::Bootstrap, "Loading library...");
        assert_eq!(lines.visible(), "Loading library...");
        lines.set_range_notice(&rows, &[]);
        assert_eq!(lines.visible(), format!("Loading library... {NOTICE}"));
        lines.set_range_notice(&rows, &[]);
        assert_eq!(lines.visible(), format!("Loading library... {NOTICE}"));
        lines.set(StatusOwner::Bootstrap, "Library loaded: 5 designs.");
        assert_eq!(lines.visible(), format!("Library loaded: 5 designs. {NOTICE}"));
        lines.clear(StatusOwner::Bootstrap);
        assert_eq!(lines.visible(), NOTICE);
        lines.set_list_state(&ListState::Searching);
        assert_eq!(lines.visible(), "Searching...");
        lines.set_list_state(&shown(0));
        lines.set_range_notice::<&str>(&[], &[]);
        assert_eq!(lines.visible(), "");
    }

    #[test]
    fn an_unusable_range_is_named_beside_the_damaged_rows() {
        const LOADED: &str = "Library loaded: 5 designs.";
        const DAMAGED: &str =
            "Incomplete: 1 damaged row is left out (design 5, the volume value).";
        let rows = ["design 5, the volume value"];
        let mut lines = StatusLines::default();
        lines.set(StatusOwner::Bootstrap, LOADED);
        lines.set_range_notice(&rows, &["Volume"]);
        assert_eq!(
            lines.visible(),
            format!("{LOADED} {DAMAGED} No usable range for Volume: the old scale stays.")
        );
        lines.set_range_notice::<&str>(&[], &["L/W Ratio", "Volume"]);
        assert_eq!(
            lines.visible(),
            format!("{LOADED} No usable range for L/W Ratio, Volume: the old scale stays.")
        );
        lines.set_range_notice(&rows, &[]);
        assert_eq!(lines.visible(), format!("{LOADED} {DAMAGED}"));
        lines.set_range_notice::<&str>(&[], &[]);
        assert_eq!(lines.visible(), LOADED);
    }

    #[test]
    fn every_line_and_the_notice_go_with_the_library() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let notice = "Incomplete: 1 damaged row is left out (design 5, the volume value).";

            show_range_notice(&ui, &["design 5, the volume value"], &[]);
            assert_eq!(library.get_range_notice(), notice);
            assert_eq!(library.get_status_message(), notice);

            clear_all(&ui);
            assert_eq!(library.get_range_notice(), "");
            assert_eq!(library.get_status_message(), "");
        });
    }

    /// An operation's message is held on its own line. Setting or
    /// clearing the search, detail, transfer or start-up line leaves the others exactly as they
    /// were, and a cleared line reveals the next one instead of blanking the header.
    #[test]
    fn one_operations_status_never_clears_or_overwrites_anothers() {
        let mut lines = StatusLines::default();
        lines.set(StatusOwner::Bootstrap, "Loading library...");
        lines.set(StatusOwner::Transfer, "Importing 3 / 9...");
        lines.set(StatusOwner::Detail, "Error loading remote detail: gone");
        lines.set_list_state(&ListState::Failed("Remote search failed: timeout".to_owned()));
        lines.set(StatusOwner::FilteredSet, "Resolving the filtered set...");
        assert_eq!(lines.visible(), "Resolving the filtered set...");
        lines.clear(StatusOwner::FilteredSet);
        assert_eq!(lines.list(), "Remote search failed: timeout");
        assert_eq!(lines.visible(), "Remote search failed: timeout");
        assert_eq!(
            lines.line(StatusOwner::Detail),
            "Error loading remote detail: gone"
        );
        assert_eq!(lines.line(StatusOwner::Transfer), "Importing 3 / 9...");
        assert_eq!(lines.line(StatusOwner::Bootstrap), "Loading library...");

        // The search recovers: its line empties, the detail error is not lost.
        lines.set_list_state(&shown(0));
        assert_eq!(lines.visible(), "Error loading remote detail: gone");
        lines.clear(StatusOwner::Detail);
        assert_eq!(
            lines.visible(),
            "Importing 3 / 9...",
            "a transfer shows above the start-up line"
        );
        lines.clear(StatusOwner::Transfer);
        assert_eq!(lines.visible(), "Loading library...");
        lines.clear(StatusOwner::Bootstrap);
        assert_eq!(lines.visible(), "");
    }

    /// Ranges that leave values out are counted and named on the
    /// start-up line, a repeated refresh does not stack the notice, and complete ranges remove
    /// it. Fails when the notice is missing, doubled or left behind.
    #[test]
    fn left_out_values_are_said_once_and_removed_when_the_ranges_are_complete() {
        let mut lines = StatusLines::default();
        lines.set(StatusOwner::Bootstrap, "Library loaded.");
        let rows = ["design 5, the volume value"];
        lines.set_range_notice(&rows, &[]);
        lines.set_range_notice(&rows, &[]);
        assert_eq!(
            lines.visible(),
            "Library loaded. Incomplete: 1 damaged row is left out (design 5, the volume value)."
        );
        lines.set(StatusOwner::Bootstrap, "Library loaded: 5 designs.");
        assert_eq!(
            lines.visible(),
            "Library loaded: 5 designs. Incomplete: 1 damaged row is left out (design 5, the \
             volume value)."
        );
        lines.set_range_notice::<&str>(&[], &[]);
        assert_eq!(lines.visible(), "Library loaded: 5 designs.");
    }

    /// Clearing a line that is empty already changes nothing, so `update` does not publish again.
    #[test]
    fn clearing_an_empty_line_is_a_no_op() {
        let mut lines = StatusLines::default();
        lines.set(StatusOwner::Bootstrap, "Library loaded: 5 designs.");
        let before = lines.clone();
        lines.clear(StatusOwner::FilteredSet);
        lines.clear(StatusOwner::Transfer);
        assert_eq!(lines, before);
        lines.set(StatusOwner::FilteredSet, "Resolving the filtered set...");
        lines.clear(StatusOwner::FilteredSet);
        assert_eq!(
            lines, before,
            "a set then clear leaves the other lines as they were"
        );
    }

    #[test]
    fn a_no_op_change_is_not_published() {
        let mut lines = StatusLines::default();
        let said = |lines: &mut StatusLines, state: ListState| {
            changed(lines, |lines| lines.set_list_state(&state)).1
        };
        assert!(!said(&mut lines, shown(0)));
        assert!(said(&mut lines, ListState::Failed("x".to_owned())));
        assert!(!said(&mut lines, ListState::Failed("x".to_owned())));
        assert!(said(&mut lines, shown(0)));
        assert_eq!(changed(&mut lines, |_| 7), (7, false));
    }

    #[test]
    fn every_answer_of_the_list_replaces_what_the_line_said() {
        const LOADED: &str = "Library loaded: 5 designs.";
        let befores = [
            ListState::Searching,
            shown(1),
            ListState::Failed("old".into()),
        ];
        let rows = [
            (ListState::Searching, "Searching..."),
            (shown(0), ""),
            (
                shown(1),
                "1 tilt filter has a tilt radius that cannot be used and is ignored.",
            ),
            (
                shown(2),
                "2 tilt filters have a tilt radius that cannot be used and are ignored.",
            ),
            (
                ListState::Shown {
                    ignored_filters: 0,
                    marks_lost: true,
                },
                "The tags and planner marks of the designs could not be read.",
            ),
            (
                ListState::Shown {
                    ignored_filters: 1,
                    marks_lost: true,
                },
                "1 tilt filter has a tilt radius that cannot be used and is ignored. The tags \
                 and planner marks of the designs could not be read.",
            ),
            (ListState::Failed("x".into()), "x"),
        ];
        for before in &befores {
            for (state, line) in &rows {
                let mut lines = StatusLines::default();
                lines.set(StatusOwner::Bootstrap, LOADED);
                lines.set_list_state(before);
                lines.set_list_state(state);
                assert_eq!(lines.list(), *line, "{before:?} then {state:?}");
                let shown = if line.is_empty() { LOADED } else { *line };
                assert_eq!(lines.visible(), shown, "{before:?} then {state:?}");
            }
        }
    }
}
