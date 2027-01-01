//! Native file and folder dialogs. This is the only place that builds an `rfd::FileDialog`.
//!
//! [`pick`] shows the dialog of a [`PickerRequest`] on a thread of its own, owned by the window
//! whose button was pressed, so it stands in front of that window, and hands the answer to a
//! continuation on the window thread. One dialog is open at a time: a second request is refused
//! with a sentence and answered like a cancelled dialog. A `#[cfg(test)]` hook
//! ([`set_test_pick_answer`]) injects a chosen path, or a cancellation, without an OS dialog.
//!
//! # Why a request struct, not a caller-supplied `rfd::FileDialog` builder
//!
//! A builder closure would need `rfd::` at every call site, defeating the single
//! construction site. Each picker's shape (kind, filters, starting directory, default
//! file name) is plain data instead, and only this module turns it into a real
//! `rfd::FileDialog`.
//!
//! # Callers
//!
//! `gui::editor::native_io::picker` wraps [`pick`] as its own `pick_file`/`PickKind`.
//! A Slint callback cannot await a dialog, so a dialog whose result is used by the window
//! (the HDR map of the Lighting tab, the remote worker's certificate folder) uses it in its
//! continuation on the UI thread.

use crate::gui::{
    background::{Lost, run_in_background},
    messages::{MessageKind, MessageWindow, tell_in},
    window_local::window_local,
    window_thread,
};
use pleochroma_editor::files::unused_file_name;
use pleochroma_formats::native::design::DESIGN_READ_EXTENSIONS;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

/// One filter row a picker offers: a label and the extensions (no leading dot) it
/// accepts. Mirrors `rfd::FileDialog::add_filter`.
///
/// Owned rather than `'static`: most filters are literals, but
/// `gui::library::detail::attachments` builds one from an attachment's runtime
/// extension, which a `'static` field would need to leak.
pub(super) struct PickerFilter {
    pub label: String,
    pub extensions: Vec<String>,
}

impl PickerFilter {
    /// "Diagram (*.png)": the name, then every pattern. Without an extension the name alone.
    #[must_use]
    pub fn named(what: &str, extensions: &[&str]) -> Self {
        let patterns: Vec<String> = extensions
            .iter()
            .map(|extension| format!("*.{extension}"))
            .collect();
        let label = if patterns.is_empty() {
            what.to_owned()
        } else {
            format!("{what} ({})", patterns.join(", "))
        };
        Self {
            label,
            extensions: extensions.iter().map(|&kind| kind.to_owned()).collect(),
        }
    }

    /// A single extension that doubles as the filter's label: `single("asc")` is
    /// `label: "asc", extensions: ["asc"]`. Build the struct literal for another label.
    #[must_use]
    pub fn single(extension: impl Into<String>) -> Self {
        let extension = extension.into();
        Self {
            extensions: vec![extension.clone()],
            label: extension,
        }
    }
}

/// Every kind of design file the program reads: Open and the library's Import lead with it.
#[must_use]
pub(super) fn all_designs_filter() -> PickerFilter {
    let kinds: Vec<&str> = DESIGN_READ_EXTENSIONS
        .iter()
        .copied()
        .chain(["asc", "gem", "gcs"])
        .collect();
    PickerFilter::named("Designs", &kinds)
}

/// Which native dialog [`pick`] should show.
#[derive(Clone, Copy)]
pub(super) enum PickerKind {
    /// A single-file "Open" picker.
    OpenFile,
    /// A single-file "Save As" picker.
    SaveFile,
    /// A Save dialog that proposes a name no file of the start folder has.
    SaveNewFile,
    /// A folder picker.
    PickFolder,
}

/// Everything one native dialog needs, as plain data: each `rfd::FileDialog` builder
/// method the app uses, as a field. See the module doc comment.
pub(super) struct PickerRequest {
    pub kind: PickerKind,
    /// `rfd::FileDialog::set_title`. `None` leaves the OS's own default title.
    pub title: Option<String>,
    /// `rfd::FileDialog::add_filter`, applied in order -- the FIRST filter is
    /// the dialog's own default/leading one, matching `rfd`'s own convention.
    pub filters: Vec<PickerFilter>,
    /// `rfd::FileDialog::set_file_name` -- a `SaveFile` picker's suggested
    /// name. Ignored for `OpenFile`/`PickFolder`.
    pub default_file_name: Option<String>,
    /// The folder to start in, or a file whose folder is meant. It need not exist: it is
    /// looked at on the dialog's thread.
    pub start_at: Option<PathBuf>,
}

/// A picker answer (`None` when cancelled), wrapped so [`TEST_PICK_ANSWER`] stays a
/// single `Option` rather than `Option<Option<PathBuf>>` (`clippy::option_option`).
struct TestPickAnswer(Option<PathBuf>);

thread_local! {
    /// Test hook: when `Some`, the NEXT [`pick`] call resolves to this answer
    /// with no OS dialog and no spawned thread, consumed (taken) exactly once.
    /// `TestPickAnswer(None)` stubs a dismissed picker.
    static TEST_PICK_ANSWER: RefCell<Option<TestPickAnswer>> = const { RefCell::new(None) };
}

/// Held by the continuation of the open dialog; a second dialog waits until it is gone.
struct DialogOpen;

window_local! {
    /// The dialog on screen, if any.
    static OPEN: Weak<DialogOpen>, holds: |_| false;
}

/// The turn of a new dialog; `None` while another one lives.
fn take_turn() -> Option<Rc<DialogOpen>> {
    OPEN.with_mut(|open| {
        if open.strong_count() > 0 {
            return None;
        }
        let turn = Rc::new(DialogOpen);
        *open = Rc::downgrade(&turn);
        Some(turn)
    })
}

/// Whether a dialog is open; if one is, `owner` is told to answer it first. For an action that
/// changes state before it asks for its dialog, so that a refused request changes nothing.
pub(super) fn refused_while_open<W: MessageWindow>(owner: &W) -> bool {
    let open = OPEN.with_mut(|open| open.strong_count() > 0);
    if open {
        tell_already_open(owner);
    }
    open
}

fn tell_already_open<W: MessageWindow>(owner: &W) {
    tell_in(
        owner,
        "A file dialog is already open. Answer it first.",
        MessageKind::Info,
    );
}

/// Test-only: see [`TEST_PICK_ANSWER`]'s own doc comment.
#[cfg(test)]
pub(super) fn set_test_pick_answer(answer: Option<PathBuf>) {
    TEST_PICK_ANSWER.with(|cell| *cell.borrow_mut() = Some(TestPickAnswer(answer)));
}

/// Pure precedence check, split out of [`pick`] purely so a test can exercise
/// the hook without a live `MainWindow`: `Some` (consuming the stashed answer)
/// when a test has stubbed one, `None` otherwise (the ordinary "show a real
/// picker" path).
fn take_test_pick_answer() -> Option<TestPickAnswer> {
    TEST_PICK_ANSWER.with(|cell| cell.borrow_mut().take())
}

/// Whether the save dialog of this build asks before it returns the name of an existing file.
/// `false` where the answer comes from a test or from the harness and no dialog is shown.
///
/// Checked for `rfd` 0.18: the GTK and zenity dialogs have the question switched on, and the
/// Windows and macOS save dialogs ask by themselves. A change of `rfd` needs a new look.
#[must_use]
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn save_dialog_asks() -> bool {
    !cfg!(test) && !crate::harness_seams_active()
}

/// Feature-off twin of `save_dialog_asks`: only a test has no dialog.
#[must_use]
#[cfg(not(feature = "ui-harness"))]
pub(in crate::gui) const fn save_dialog_asks() -> bool {
    !cfg!(test) && !crate::harness_seams_active()
}

/// Short name of a picker kind, for the UI harness's "unexpected file dialog" report.
#[cfg(feature = "ui-harness")]
const fn kind_label(kind: PickerKind) -> &'static str {
    match kind {
        PickerKind::OpenFile => "open file",
        PickerKind::SaveFile | PickerKind::SaveNewFile => "save file",
        PickerKind::PickFolder => "pick folder",
    }
}

/// The `ui-harness` replacement for the native dialog: the next queued answer of
/// `crate::harness_support` (an empty queue records an "unexpected file dialog" failure
/// and answers "cancelled"). `None` means the real dialog is shown, which is also what a
/// build does when the harness does not drive it (`armed` is false).
#[cfg(feature = "ui-harness")]
fn harness_answer(armed: bool, request: &PickerRequest) -> Option<TestPickAnswer> {
    if !armed {
        return None;
    }
    let title = request.title.as_deref().unwrap_or("<untitled>");
    let detail = format!(
        "{title} ({}, suggested name {:?})",
        kind_label(request.kind),
        request.default_file_name
    );
    Some(TestPickAnswer(crate::harness_support::next_picker_answer(
        &detail,
    )))
}

/// Feature-off twin of [`harness_answer`]: never answers, so [`pick`] shows the real dialog.
#[cfg(all(test, not(feature = "ui-harness")))]
const fn harness_answer(_armed: bool, _request: &PickerRequest) -> Option<TestPickAnswer> {
    None
}

/// The extensions a dialog is given for `extensions`: as they are, or, where the dialog
/// compares a pattern with the letter case (`case_matters`, the Linux dialogs match it as
/// written), each one in lower case, upper case and with one capital.
fn spellings(extensions: &[String], case_matters: bool) -> Vec<String> {
    if !case_matters {
        return extensions.to_vec();
    }
    let mut all: Vec<String> = Vec::new();
    for extension in extensions {
        let lower = extension.to_lowercase();
        let mut letters = lower.chars();
        let capital: String = letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect()
        });
        for spelling in [lower, extension.to_uppercase(), capital] {
            if !all.contains(&spelling) {
                all.push(spelling);
            }
        }
    }
    all
}

/// Turns a [`PickerRequest`] into an `rfd::FileDialog` owned by `owner`. Runs on the window
/// thread, which alone may read the window's handle; the dialog itself may cross threads.
fn dialog_for(owner: &slint::Window, request: &PickerRequest) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = &request.title {
        dialog = dialog.set_title(title);
    }
    let case_matters = cfg!(not(any(windows, target_os = "macos")));
    for filter in &request.filters {
        let patterns = spellings(&filter.extensions, case_matters);
        let extensions: Vec<&str> = patterns.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(&filter.label, &extensions);
    }
    if let Some(name) = &request.default_file_name {
        dialog = dialog.set_file_name(name);
    }
    dialog.set_parent(&owner.window_handle())
}

/// The folder a dialog starts in for `start_at`, as a full path: `start_at` itself if it is a
/// folder, the folder of `start_at` if it is a file, `None` otherwise. Asks the disk.
pub(super) fn existing_folder(start_at: &Path) -> Option<PathBuf> {
    window_thread::note_blocking("the start folder of a file dialog");
    if start_at.as_os_str().is_empty() {
        return None;
    }
    // Made full before the disk is asked: the Windows dialog ignores a relative folder.
    let path = std::path::absolute(start_at).ok()?;
    if path.is_dir() {
        Some(path)
    } else if path.is_file() {
        path.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

/// `name`, numbered while a file of that name is in `folder`. For the dialog's thread.
fn free_name(name: &str, folder: &Path) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    unused_file_name(stem, extension, |candidate| folder.join(candidate).exists())
}

/// Shows the dialog and returns the chosen path (`None` on cancel or dismiss). Runs on the
/// dialog's thread. `default_name` is the proposed name a [`PickerKind::SaveNewFile`] dialog
/// numbers.
fn show(
    mut dialog: rfd::FileDialog,
    kind: PickerKind,
    start_at: Option<&Path>,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    if let Some(folder) = start_at.and_then(existing_folder) {
        if matches!(kind, PickerKind::SaveNewFile)
            && let Some(name) = default_name
        {
            dialog = dialog.set_file_name(free_name(name, &folder));
        }
        dialog = dialog.set_directory(folder);
    }
    match kind {
        PickerKind::OpenFile => dialog.pick_file(),
        PickerKind::SaveFile | PickerKind::SaveNewFile => dialog.save_file(),
        PickerKind::PickFolder => dialog.pick_folder(),
    }
}

/// The one entry point every native file and folder picker uses: shows `request`'s dialog,
/// owned by `owner` (the window whose button was pressed), and delivers the result (`None` on
/// cancel or dismiss) to `on_done` on the window thread. While another dialog is open the
/// request is refused and answered `None`. The caller must not hold a borrow of its own state
/// across this call: pick first, then borrow. `on_done` never runs if the window closed while
/// the dialog was open.
pub(super) fn pick<W: MessageWindow>(
    owner: &W,
    request: PickerRequest,
    on_done: impl FnOnce(&W, Option<PathBuf>) + 'static,
) {
    if let Some(TestPickAnswer(answer)) = take_test_pick_answer() {
        on_done(owner, answer);
        return;
    }
    let Some(turn) = take_turn() else {
        on_done(owner, None);
        tell_already_open(owner);
        return;
    };
    #[cfg(feature = "ui-harness")]
    if crate::harness_seams_active() {
        pick_for_harness(owner, &request, turn, on_done);
        return;
    }
    let dialog = dialog_for(owner.window(), &request);
    let kind = request.kind;
    let start_at = request.start_at;
    let default_name = request.default_file_name;
    run_dialog(
        owner,
        turn,
        move || show(dialog, kind, start_at.as_deref(), default_name.as_deref()),
        on_done,
    );
}

/// Checks the injected refusal before reserving any queued answer on the window thread.
#[cfg(feature = "ui-harness")]
fn pick_for_harness<W: MessageWindow>(
    owner: &W,
    request: &PickerRequest,
    turn: Rc<DialogOpen>,
    on_done: impl FnOnce(&W, Option<PathBuf>) + 'static,
) {
    use crate::harness_support::{FILE_DIALOGS, take_thread_refusal};

    if take_thread_refusal(DIALOG_THREAD) {
        let refused = Lost::NotStarted("refused by the UI harness".into());
        land(owner, turn, Err(refused), on_done);
        return;
    }
    let queued = harness_answer(true, request).and_then(|answer| answer.0);
    if FILE_DIALOGS.is_closed() {
        run_dialog(owner, turn, move || {
            FILE_DIALOGS.wait();
            queued
        }, on_done);
    } else {
        land(owner, turn, Ok(queued), on_done);
    }
}

/// Runs the dialog's `work` on its thread and lands the answer with [`land`].
fn run_dialog<W: MessageWindow>(
    owner: &W,
    turn: Rc<DialogOpen>,
    work: impl FnOnce() -> Option<PathBuf> + Send + 'static,
    on_done: impl FnOnce(&W, Option<PathBuf>) + 'static,
) {
    run_in_background(DIALOG_THREAD, owner, work, move |owner, answer| {
        land(owner, turn, answer, on_done);
    });
}

/// Hands the answer of the dialog to the action behind it. A dialog that never showed counts as
/// cancelled.
fn land<W: MessageWindow>(
    owner: &W,
    turn: Rc<DialogOpen>,
    answer: Result<Option<PathBuf>, Lost>,
    on_done: impl FnOnce(&W, Option<PathBuf>),
) {
    // Free before the action runs: many of them open the next dialog or question.
    drop(turn);
    match answer {
        Ok(picked) => on_done(owner, picked),
        Err(lost) => {
            on_done(owner, None);
            // After the cancel path, so its own message does not replace the cause.
            tell_in(
                owner,
                &lost.sentence("The file dialog could not be opened"),
                MessageKind::Error,
            );
        }
    }
}

/// The thread a native dialog runs on.
const DIALOG_THREAD: &str = "file-dialog";

#[cfg(test)]
mod tests {
    use super::{
        PickerFilter, PickerKind, PickerRequest, TEST_PICK_ANSWER, TestPickAnswer,
        existing_folder, free_name, harness_answer, land, pick, refused_while_open,
        save_dialog_asks, set_test_pick_answer, spellings, take_test_pick_answer, take_turn,
    };
    use crate::{
        MessageModel, RoughPlannerWindow,
        gui::{
            background::{Lost, Posted, Reply},
            messages::{MessageKind, tell_in},
            window_local,
            window_release::release_window_state,
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle as _;
    use std::{
        cell::RefCell,
        path::{Path, PathBuf},
        rc::Rc,
    };

    #[test]
    fn the_release_and_the_closing_close_the_same_windows() {
        release_window_state();
        release_window_state();

        let token = Rc::new(());
        let twin = Rc::clone(&token);
        let posted = Posted::default();
        let reply = Reply::<()>::expect_with(posted.poster(), move |_| drop(token));
        let held = window_local::held();
        assert!(
            held.iter().any(|name| name.ends_with("reply WAITING")),
            "expected the waiting continuation, got {held:?}"
        );

        release_window_state();

        assert_eq!(Rc::strong_count(&twin), 1);
        assert_eq!(window_local::held(), [] as [&str; 0]);
        drop(reply);
    }

    fn request() -> PickerRequest {
        PickerRequest {
            kind: PickerKind::PickFolder,
            title: None,
            filters: Vec::new(),
            default_file_name: None,
            start_at: None,
        }
    }

    #[test]
    fn a_start_folder_is_the_folder_itself_or_that_of_the_file() {
        let dir = tempfile::tempdir().expect("a folder");
        let folder = dir.path();
        std::fs::write(folder.join("map.hdr"), b"x").expect("a file");
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let rows = [
            (folder.to_path_buf(), Some(folder.to_path_buf())),
            (folder.join("map.hdr"), Some(folder.to_path_buf())),
            (folder.join("missing"), None),
            (folder.join("missing/map.hdr"), None),
            (PathBuf::new(), None),
            (
                PathBuf::from("src"),
                Some(std::path::absolute("src").expect("a full path")),
            ),
            (PathBuf::from("Cargo.toml"), Some(manifest.to_path_buf())),
        ];
        for (start_at, wanted) in rows {
            let got = existing_folder(&start_at);
            assert_eq!(got, wanted, "{}", start_at.display());
            assert!(got.is_none_or(|path| path.is_absolute()));
        }
    }

    #[test]
    fn a_second_file_dialog_is_refused_in_the_window_that_asked() {
        on_ui_thread(|| {
            let planner = RoughPlannerWindow::new().expect("a window");
            let answers = Rc::new(RefCell::new(Vec::new()));
            let store = |answers: &Rc<RefCell<Vec<Option<PathBuf>>>>| {
                let answers = Rc::clone(answers);
                move |_: &RoughPlannerWindow, answer| answers.borrow_mut().push(answer)
            };
            // A held turn: without it `pick` would open a real dialog here.
            let turn = take_turn().expect("free");
            pick(&planner, request(), store(&answers));
            assert_eq!(*answers.borrow(), [None]);
            let message = planner.global::<MessageModel>();
            assert_eq!(
                message.get_text(),
                "A file dialog is already open. Answer it first."
            );
            assert_eq!(message.get_kind(), "info");

            drop(turn);
            message.set_text("".into());
            set_test_pick_answer(Some(PathBuf::from("a.asc")));
            pick(&planner, request(), store(&answers));
            assert_eq!(*answers.borrow(), [None, Some(PathBuf::from("a.asc"))]);
            assert_eq!(message.get_text(), "");
        });
    }

    #[test]
    fn a_caller_that_asks_first_is_refused_only_while_a_dialog_is_open() {
        on_ui_thread(|| {
            let planner = RoughPlannerWindow::new().expect("a window");
            let message = planner.global::<MessageModel>();
            assert!(!refused_while_open(&planner));
            assert_eq!(message.get_text(), "");

            let turn = take_turn().expect("free");
            assert!(refused_while_open(&planner));
            assert_eq!(
                message.get_text(),
                "A file dialog is already open. Answer it first."
            );
            assert_eq!(message.get_kind(), "info");

            drop(turn);
            assert!(!refused_while_open(&planner));
        });
    }

    #[test]
    fn the_turn_ends_with_the_continuation() {
        let first = take_turn();
        assert!(first.is_some());
        assert!(take_turn().is_none());
        drop(first);
        let held = take_turn();
        assert!(held.is_some());
        window_local::release_all();
        assert!(take_turn().is_some());
    }

    #[test]
    fn an_answer_reaches_the_action_after_the_turn_is_free() {
        on_ui_thread(|| {
            let picked = PathBuf::from("a.obj");
            let rows = [
                (Ok(Some(picked.clone())), Some(picked), ""),
                (Ok(None), None, ""),
                (
                    Err(Lost::NotStarted("no threads".into())),
                    None,
                    "The file dialog could not be opened: the worker thread could not be \
                     created (no threads).",
                ),
                (
                    Err(Lost::Panicked),
                    None,
                    "The file dialog could not be opened: the work stopped because of an \
                     internal error.",
                ),
            ];
            for (answer, wanted, said) in rows {
                let planner = RoughPlannerWindow::new().expect("a window");
                let got = Rc::new(RefCell::new(None));
                let seen = Rc::clone(&got);
                let turn = take_turn().expect("free");
                land(&planner, turn, answer, move |owner, picked| {
                    tell_in(owner, "cancelled", MessageKind::Info);
                    *seen.borrow_mut() = Some((picked, take_turn().is_some()));
                });
                assert_eq!(*got.borrow(), Some((wanted, true)));
                let message = planner.global::<MessageModel>();
                if said.is_empty() {
                    assert_eq!(message.get_text(), "cancelled");
                } else {
                    // The cause stands on top of what the cancel path wrote.
                    assert_eq!(message.get_text(), said);
                    assert_eq!(message.get_kind(), "error");
                }
            }
        });
    }

    #[test]
    fn a_filter_is_named_with_all_its_patterns() {
        let one = PickerFilter::named("Diagram", &["png"]);
        assert_eq!(one.label, "Diagram (*.png)");
        assert_eq!(one.extensions, ["png"]);
        let two = PickerFilter::named("Pictures", &["png", "jpg"]);
        assert_eq!(two.label, "Pictures (*.png, *.jpg)");
        assert_eq!(two.extensions, ["png", "jpg"]);
        let none = PickerFilter::named("All", &[]);
        assert_eq!(none.label, "All");
        assert_eq!(none.extensions, [] as [String; 0]);
    }

    #[test]
    fn a_filter_offers_the_spellings_a_strict_dialog_needs() {
        let rows: [(&[&str], bool, &[&str]); 6] = [
            (&["asc"], true, &["asc", "ASC", "Asc"]),
            (&["gcs", "GCS"], true, &["gcs", "GCS", "Gcs"]),
            (&["7z"], true, &["7z", "7Z"]),
            (&[""], true, &[""]),
            (&["psdd", "asc"], false, &["psdd", "asc"]),
            (&[], true, &[]),
        ];
        for (given, case_matters, expected) in rows {
            let given: Vec<String> = given.iter().map(|&text| text.to_owned()).collect();
            assert_eq!(spellings(&given, case_matters), expected, "{given:?}");
        }
    }

    /// A name already in the folder of the dialog is numbered after it is made safe, and a
    /// long one gives way to the number without splitting a character.
    #[test]
    fn a_taken_name_is_numbered_in_the_folder_of_the_dialog() {
        let folder = tempfile::tempdir().expect("export folder");
        let long = format!("{}.asc", "é".repeat(120));
        for name in ["a_b.asc", long.as_str(), "notes"] {
            std::fs::write(folder.path().join(name), b"x").expect("an earlier export");
        }
        let numbered = format!("{} (2).asc", "é".repeat(116));
        for (name, expected) in [
            ("a_b.asc", "a_b (2).asc"),
            (long.as_str(), numbered.as_str()),
            ("Oval.asc", "Oval.asc"),
            ("notes", "notes (2)"),
            ("new", "new"),
            ("CON.gcs", "_CON.gcs"),
        ] {
            assert_eq!(free_name(name, folder.path()), expected, "{name}");
        }
        assert_eq!(
            free_name("a_b.asc", &folder.path().join("missing")),
            "a_b.asc"
        );
    }

    /// The test hook is consumed exactly once, and `None` stubs a dismissed picker.
    #[test]
    fn pick_test_hook_is_consumed_exactly_once() {
        // Cleared first: the thread-local may hold an answer another test left behind.
        // (The real dialog path needs a display and is not exercised here.)
        TEST_PICK_ANSWER.with(|cell| *cell.borrow_mut() = None);
        assert!(take_test_pick_answer().is_none());

        set_test_pick_answer(Some(PathBuf::from("chosen.asc")));
        let answer = take_test_pick_answer().expect("a stashed answer must be returned");
        assert_eq!(answer.0, Some(PathBuf::from("chosen.asc")));
        // Consumed: a second take before another `set` sees nothing stashed.
        assert!(take_test_pick_answer().is_none());

        // `Some(None)` stubs a dismissed picker -- distinct from "no hook at all".
        set_test_pick_answer(None);
        assert_eq!(take_test_pick_answer().expect("stashed").0, None);
    }

    /// With the seams switched off a harness build opens the dialog like any other.
    #[test]
    fn the_harness_answers_only_while_its_seams_are_armed() {
        let request = PickerRequest {
            kind: PickerKind::OpenFile,
            title: Some("Open Design".to_owned()),
            filters: Vec::new(),
            default_file_name: None,
            start_at: None,
        };
        assert!(harness_answer(false, &request).is_none());
        #[cfg(feature = "ui-harness")]
        {
            use crate::harness_support::{
                pending_picker_answers, queue_picker_cancel, queue_picker_path,
            };

            queue_picker_path("chosen.asc");
            assert!(harness_answer(false, &request).is_none());
            assert_eq!(pending_picker_answers(), 1);
            let answer = harness_answer(true, &request).expect("an armed harness answers");
            assert_eq!(answer.0, Some(PathBuf::from("chosen.asc")));
            queue_picker_cancel();
            let answer = harness_answer(true, &request).expect("an armed harness answers");
            assert_eq!(answer.0, None);
            assert_eq!(pending_picker_answers(), 0);
        }
    }

    #[cfg(feature = "ui-harness")]
    #[test]
    fn refusing_a_harness_dialog_keeps_the_answer_for_the_retry() {
        use crate::harness_support::{
            FILE_DIALOGS, pending_picker_answers, queue_picker_path, refuse_next_thread,
        };

        on_ui_thread(|| {
            let planner = RoughPlannerWindow::new().expect("a window");
            let message = planner.global::<MessageModel>();
            let chosen = PathBuf::from("chosen.asc");
            assert!(crate::harness_seams_active());
            for held in [false, true] {
                assert_eq!(pending_picker_answers(), 0);
                queue_picker_path(chosen.clone());
                let gate = held.then(|| FILE_DIALOGS.block());
                let fault = refuse_next_thread(super::DIALOG_THREAD);
                let answers = Rc::new(RefCell::new(Vec::new()));
                let ask = || {
                    let answers = Rc::clone(&answers);
                    pick(&planner, request(), move |_, answer| answers.borrow_mut().push(answer));
                };

                let turn = take_turn().expect("a free dialog before the busy control");
                ask();
                assert!(!fault.reached());
                assert_eq!(pending_picker_answers(), 1);
                assert_eq!(message.get_text(), "A file dialog is already open. Answer it first.");
                drop(turn);

                ask();
                assert!(fault.reached());
                assert_eq!(pending_picker_answers(), 1);
                assert!(gate.as_ref().is_none_or(|gate| gate.waiting() == 0));
                assert_eq!(*answers.borrow(), [None, None]);
                assert_eq!(message.get_kind(), "error");
                assert_eq!(
                    message.get_text(),
                    "The file dialog could not be opened: the worker thread could not be created (refused by the UI harness).",
                );

                drop(fault);
                drop(gate);
                ask();
                assert_eq!(*answers.borrow(), [None, None, Some(chosen.clone())]);
                assert_eq!(pending_picker_answers(), 0);
            }
        });
    }

    /// No test shows a dialog, so there the window asks about an existing file itself.
    #[test]
    fn a_build_without_a_dialog_asks_itself() {
        assert!(!save_dialog_asks());
    }

    /// Pins the wrapper's single field, so a rename shows up in this module's tests.
    #[test]
    fn test_pick_answer_wraps_the_answer_directly() {
        assert_eq!(TestPickAnswer(None).0, None);
    }
}
