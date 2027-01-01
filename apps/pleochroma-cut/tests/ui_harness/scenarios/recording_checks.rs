//! Scenarios: the checks the tutorial video harness relies on, run against the live app.
//!
//! The video target records and has no tests of its own, so the parts it shares with the library
//! (`harness_support`) are driven here: the privacy scan over every window,
//! the notice reader and its lifecycle and the verdict of the History
//! lesson's edit after Undo.

use super::{
    Scenario, dialogs,
    editor::{Card, template_design},
    existing_install,
    secondary_windows::wait_open,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    CompareModel, EditorModel, HelpModel, MainWindow, PathsModel, RoughPlanModel, Zoning,
    harness_privacy::PRIVATE_ON_SCREEN,
    harness_support::{
        self,
        notice::{NoticeHooks, NoticeRegistration, register},
        save_checked, scan_shown_windows, shown_windows,
        verdicts::{HistoryEditor, TierFace, edit_after_undo, toast_fails_step},
        window_name,
    },
};
use slint::{ComponentHandle, Model};
use std::{fs, panic, time::Duration};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "recording_privacy_scan",
            seed: existing_install,
            run: privacy_scan_reads_every_window,
        },
        Scenario {
            name: "recording_notice_reader",
            seed: existing_install,
            run: notice_reader_lifecycle,
        },
        Scenario {
            name: "recording_messages",
            seed: existing_install,
            run: recording_messages,
        },
        Scenario {
            name: "recording_edit_after_undo",
            seed: existing_install,
            run: edit_after_undo_drops_the_redo,
        },
    ]
}

/// The label of each shown window with the lower-case accessible labels in it.
fn labels_by_window(ui: &MainWindow) -> Vec<(&'static str, Vec<String>)> {
    shown_windows(ui)
        .iter()
        .map(|window| {
            let texts = window
                .view
                .elements()
                .iter()
                .filter_map(uiprobe::ElementHandle::accessible_label)
                .map(|label| label.to_lowercase())
                .collect();
            (window.label, texts)
        })
        .collect()
}

/// Every window of the app, as the inventory orders and names them.
const OPEN: [&str; 10] = [
    "main",
    "Help",
    "Rough Planner",
    "Rough Color wizard",
    "Compare",
    "Locate Inclusion",
    "Camera Rig",
    "Color Pattern",
    "Material Reference",
    "Paths",
];

/// Opens all nine secondary windows over the open design; `false` when one that others need did
/// not come up.
fn open_every_window(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.invoke_snapshot_design();
    if !wait_until(Duration::from_secs(15), || editor.get_has_snapshot())
        || !dialogs::nudge_first_tier(ui)
    {
        return false;
    }
    ui.global::<CompareModel>().invoke_open_snapshot();
    ui.global::<HelpModel>().invoke_open_context_help();
    editor.invoke_open_material_reference("Diamond".into());
    ui.global::<PathsModel>().invoke_pop_out();
    harness_support::open_color_pattern_window(ui);
    ui.global::<RoughPlanModel>().invoke_open();
    if !wait_open(SecondaryWindow::RoughPlanner, true, 10) {
        return false;
    }
    let Some(planner) = harness_support::rough_planner_window() else {
        return false;
    };
    pump(300);
    planner.global::<Zoning>().invoke_open_rough_colour();
    planner.global::<RoughPlanModel>().invoke_locate_inclusion();
    if !wait_open(SecondaryWindow::Locate, true, 10) {
        return false;
    }
    let Some(locate) = harness_support::locate_window() else {
        return false;
    };
    locate.invoke_edit_rigs();
    true
}

/// A word that only one secondary window shows must make the scan refuse,
/// naming that window and never the word; each window is opened while the main window is clean.
/// Fails when a window is dropped from the inventory.
fn privacy_scan_reads_every_window(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let labels = || -> Vec<&'static str> { shown_windows(&ui).iter().map(|w| w.label).collect() };
    let opened = open_every_window(&ui) && wait_until(Duration::from_secs(10), || labels() == OPEN);
    if !ctx.expect(
        opened,
        "privacy-windows-open",
        format!("the windows shown are {:?}", labels()),
    ) {
        return;
    }
    pump(300);
    let clean = vec!["zq7marker9x".to_owned()];
    ctx.expect(
        scan_shown_windows(&ui, &clean).is_ok_and(|windows| windows.len() == OPEN.len()),
        "privacy-clean-control",
        "a marker no window shows was reported, or a window was skipped",
    );
    let shown = shown_windows(&ui);
    ctx.expect(
        shown
            .iter()
            .all(|window| window_name(&shown, window.window(), false) == window.name),
        "privacy-log-names",
        "the debug log would name a window's pointer action for another window",
    );
    let by_window = labels_by_window(&ui);
    for (label, texts) in by_window.iter().skip(1) {
        let wanted = format!("private text in the {label} window");
        let marker = texts.iter().find(|text| {
            text.len() >= 8
                && !wanted.to_lowercase().contains(text.as_str())
                && by_window.iter().all(|(other, others)| {
                    other == label || !others.iter().any(|o| o.contains(text.as_str()))
                })
        });
        let Some(marker) = marker else {
            ctx.expect(
                false,
                "privacy-marker",
                format!("no text is shown by the {label} window alone"),
            );
            continue;
        };
        let found = scan_shown_windows(&ui, std::slice::from_ref(marker)).err();
        ctx.expect(
            found.as_deref() == Some(wanted.as_str()),
            "privacy-secondary-window",
            format!("a text of the {label} window alone gave {found:?}"),
        );
        if *label == "Help" {
            the_recording_guard_names_the_window(ctx, &ui, std::slice::from_ref(marker), &clean);
        }
    }
    raise(&ui, "info", "Saved for zq7marker9x");
    pump(100);
    let found = scan_shown_windows(&ui, &clean).err();
    ctx.expect(
        found
            .as_deref()
            .is_some_and(|said| !said.contains("zq7marker9x")),
        "privacy-toast",
        format!("a toast with the marker gave {found:?}"),
    );
    a_refused_capture_writes_nothing(ctx, &ui, &clean, false);
    ui.set_toast_visible(false);
    pump(1000);
    ctx.expect(
        scan_shown_windows(&ui, &clean).is_ok(),
        "privacy-after-dismissal",
        "the scan still refuses after the toast was dismissed",
    );
    a_refused_capture_writes_nothing(ctx, &ui, &clean, true);
    text_of_one_field_is_refused(ctx, &ui, "description");
    text_of_one_field_is_refused(ctx, &ui, "placeholder");
    text_of_an_open_popup_is_refused(ctx, &ui);
}

/// The guard the recorder asks, over the live windows: with `marked` (a word the Help window
/// alone shows) it hands the recorder its one harmless word and explains the recorder's error by the
/// place; with `clean` it says nothing.
fn the_recording_guard_names_the_window(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    marked: &[String],
    clean: &[String],
) {
    let guard = harness_support::screen_guard(ui, marked);
    let texts = guard.texts();
    let said = guard.explain("x".to_owned());
    ctx.expect(
        texts == [PRIVATE_ON_SCREEN]
            && said == "private text in the Help window"
            && !marked.iter().any(|word| said.contains(word.as_str())),
        "privacy-recording-guard",
        format!("the guard gave {texts:?} and {said:?}"),
    );
    let guard = harness_support::screen_guard(ui, clean);
    let texts = guard.texts();
    let said = guard.explain("x".to_owned());
    ctx.expect(
        texts.is_empty() && said == "x",
        "privacy-recording-guard-clean",
        format!("a clean screen gave {texts:?} and {said:?}"),
    );
}

/// An error that a later notice covers, and that Escape then takes off the screen, is still in
/// the log.
fn recording_messages(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::clear_messages();
    let mark = harness_support::message_mark();
    raise(&ui, "error", "a");
    raise(&ui, "info", "b");
    // Each Escape dismisses the newest card: first the notice, then the error.
    ctx.press("Escape");
    ctx.press("Escape");
    pump(100);
    let heard = harness_support::messages_since(mark);
    let found = harness_support::first_problem(&heard).map(|message| message.text.clone());
    ctx.expect(
        found.as_deref() == Some("a"),
        "recording-log",
        format!("the log gave {found:?}"),
    );
    let shown = harness_support::shown_problem().map(|problem| problem.text);
    ctx.expect(
        shown.is_none(),
        "recording-log-hidden",
        format!("{shown:?} is still shown, so this check proves nothing"),
    );
}

/// The failure capture's own write path: with private text on screen no folder is made and
/// nothing is written; on a clean screen (`clean_screen`) every window gets its file.
fn a_refused_capture_writes_nothing(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    words: &[String],
    clean_screen: bool,
) {
    let Ok(base) = tempfile::tempdir() else {
        ctx.expect(false, "capture-folder", "no temporary folder");
        return;
    };
    let folder = base.path().join("failure");
    let saved = save_checked(
        ui,
        words,
        |window| Ok(window.label.as_bytes().to_vec()),
        || {
            fs::create_dir(&folder)
                .map(|()| folder.clone())
                .map_err(|error| error.to_string())
        },
        |into, name, picture| {
            fs::write(into.join(name), picture).map_err(|error| error.to_string())
        },
    );
    if clean_screen {
        let written = fs::read_dir(&folder).map_or(0, Iterator::count);
        ctx.expect(
            saved.is_ok() && written == OPEN.len(),
            "capture-clean-control",
            format!("{written} files written: {saved:?}"),
        );
    } else {
        ctx.expect(
            saved
                .as_ref()
                .is_err_and(|said| !said.contains("zq7marker9x"))
                && !folder.exists(),
            "capture-refused",
            format!("a capture with private text on screen gave {saved:?}"),
        );
    }
}

/// Every element text of every shown window: the window, the field, the lower-case text.
fn element_texts(ui: &MainWindow) -> Vec<(&'static str, &'static str, String)> {
    let mut texts = Vec::new();
    for window in shown_windows(ui) {
        for element in window.view.elements() {
            for (field, text) in [
                ("label", element.accessible_label()),
                ("description", element.accessible_description()),
                ("placeholder", element.accessible_placeholder_text()),
                ("value", element.accessible_value()),
            ] {
                if let Some(text) = text {
                    texts.push((window.label, field, text.to_lowercase()));
                }
            }
        }
    }
    texts
}

/// A text that only `field` of one window holds must be refused under that window's name.
fn text_of_one_field_is_refused(ctx: &mut Ctx<'_>, ui: &MainWindow, field: &str) {
    let texts = element_texts(ui);
    let only = texts.iter().find(|(label, in_field, text)| {
        *in_field == field
            && text.len() >= 8
            && !format!("private text in the {label} window")
                .to_lowercase()
                .contains(text.as_str())
            && texts.iter().all(|(other, other_field, others)| {
                (other == label && *other_field == field) || !others.contains(text.as_str())
            })
    });
    let Some((label, _, marker)) = only else {
        ctx.expect(
            false,
            "privacy-field-marker",
            format!("no {field} text is alone"),
        );
        return;
    };
    let found = scan_shown_windows(ui, std::slice::from_ref(marker)).err();
    ctx.expect(
        found == Some(format!("private text in the {label} window")),
        "privacy-field",
        format!("a {field} of the {label} window gave {found:?}"),
    );
}

/// A text that only an open popup shows is refused; with the popup closed the same word
/// passes.
fn text_of_an_open_popup_is_refused(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let before = element_texts(ui);
    let opener = ctx
        .app
        .main_view()
        .controls()
        .into_iter()
        .find(|control| control.label == "File" && control.enabled);
    let Some(opener) = opener else {
        ctx.expect(
            false,
            "privacy-popup-opener",
            "no File menu button on screen",
        );
        return;
    };
    opener.handle.invoke_accessible_default_action();
    pump(300);
    let marker = element_texts(ui).into_iter().find(|(label, _, text)| {
        *label == "main"
            && text.len() >= 4
            && !"private text in the main window".contains(text.as_str())
            && before
                .iter()
                .all(|(_, _, old)| !old.contains(text.as_str()))
    });
    let Some((_, _, marker)) = marker else {
        ctx.expect(false, "privacy-popup-marker", "the menu added no new text");
        return;
    };
    let words = std::slice::from_ref(&marker);
    let found = scan_shown_windows(ui, words).err();
    ctx.expect(
        found.as_deref() == Some("private text in the main window"),
        "privacy-popup",
        format!("a text of the open menu gave {found:?}"),
    );
    ctx.press("Escape");
    pump(300);
    let closed = scan_shown_windows(ui, words).err();
    let left = element_texts(ui);
    let menu_open = left.iter().any(|(_, _, text)| text == "file menu");
    let holders: Vec<&(&str, &str, String)> = left
        .iter()
        .filter(|(_, _, text)| text.contains(marker.as_str()))
        .collect();
    ctx.expect(
        closed.is_none(),
        "privacy-popup-closed",
        format!(
            "after Escape (File menu still open: {menu_open}) the word {marker:?} still gave \
             {closed:?}; it stands in {holders:?}"
        ),
    );
}

type Reader = Box<dyn FnMut() -> Option<(String, String)>>;

/// The runner's hooks, keeping what was registered so the scenario can call it itself.
#[derive(Default)]
struct Hooks {
    reader: Option<Reader>,
    clear: Option<Box<dyn FnMut()>>,
}

impl NoticeHooks for Hooks {
    fn on_error_notice(
        &mut self,
        _window: &str,
        notice: impl FnMut() -> Option<(String, String)> + 'static,
    ) {
        self.reader = Some(Box::new(notice));
    }

    fn clear_notice_with(&mut self, clear: impl FnMut() + 'static) {
        self.clear = Some(Box::new(clear));
    }
}

impl Hooks {
    fn read(&mut self) -> Option<(String, String)> {
        self.reader.as_mut().and_then(|reader| reader())
    }
}

fn raise(ui: &MainWindow, kind: &str, message: &str) {
    pleochroma_cut::harness_support::raise_message(ui, kind, message);
}

/// The registered reader sees a toast while the scenario holds the app
/// mutably, sanitized; the registration ends with the scenario, also on unwind. Fails when the
/// window is not published, when the reader borrows the app, or when a drop keeps it connected.
fn notice_reader_lifecycle(ctx: &mut Ctx<'_>) {
    let words = vec!["zq7marker9x".to_owned()];
    let mut hooks = Hooks::default();
    let registration = register(&mut hooks, &words);
    raise(ctx.app.ui(), "error", "The library could not be read");
    let unpublished = hooks.read();
    ctx.expect(
        unpublished.is_none(),
        "notice-before-launch",
        format!("read {unpublished:?} before a window was published"),
    );
    registration.slot().publish(ctx.app.ui());
    let startup = hooks.read();
    ctx.expect(
        startup
            == Some((
                "error".to_owned(),
                "The library could not be read".to_owned(),
            )),
        "notice-startup",
        format!("the startup notice read {startup:?}"),
    );
    raise(
        ctx.app.ui(),
        "error",
        "Cannot open C:/Users/zq7marker9x/a.asc",
    );
    let live = hooks.read();
    ctx.expect(
        live == Some(("error".to_owned(), "private text in a toast".to_owned())),
        "notice-sanitized",
        format!("the live notice read {live:?}"),
    );
    if let Some(clear) = hooks.clear.as_mut() {
        clear();
    }
    let previous = hooks.read();
    ctx.expect(
        previous == startup,
        "notice-clears-one-card",
        format!("the previous notice read {previous:?} after clearing the newest one"),
    );
    if let Some(clear) = hooks.clear.as_mut() {
        clear();
    }
    ctx.expect(
        !ctx.app.ui().get_toast_visible() && hooks.read().is_none(),
        "notice-cleared",
        "the registered clearer did not hide the notice",
    );
    raise(ctx.app.ui(), "info", "Design saved");
    let benign = hooks.read();
    ctx.expect(
        benign
            .as_ref()
            .is_some_and(|(kind, _)| !toast_fails_step(kind)),
        "notice-info-control",
        format!("an info notice read {benign:?}"),
    );
    notice_registration_ends(ctx, hooks, registration, &words);
}

/// The second half of [`notice_reader_lifecycle`]: a dropped window, a second run, the end of
/// the registration and an unwinding scenario.
fn notice_registration_ends(
    ctx: &mut Ctx<'_>,
    mut hooks: Hooks,
    registration: NoticeRegistration,
    words: &[String],
) {
    let relaunched = ctx.app.relaunch(ctx.profile, &ctx.seed);
    if !ctx.expect(
        relaunched.is_ok(),
        "notice-relaunch",
        format!("{relaunched:?}"),
    ) {
        return;
    }
    raise(ctx.app.ui(), "info", "Second window");
    let dropped = hooks.read();
    ctx.expect(
        dropped.is_none(),
        "notice-dropped-window",
        format!("the closed window still read {dropped:?}"),
    );
    registration.slot().publish(ctx.app.ui());
    let second = hooks.read();
    ctx.expect(
        second == Some(("info".to_owned(), "Second window".to_owned())),
        "notice-second-run",
        format!("the second window read {second:?}"),
    );
    drop(registration);
    let ended = hooks.read();
    ctx.expect(
        ended.is_none(),
        "notice-ended",
        format!("an ended registration read {ended:?}"),
    );
    let mut unwound = Hooks::default();
    let ui = ctx.app.ui();
    // `resume_unwind` unwinds without running the panic hook, so no panic finding is recorded.
    let outcome = panic::catch_unwind(panic::AssertUnwindSafe(|| {
        let registration = register(&mut unwound, words);
        registration.slot().publish(ui);
        panic::resume_unwind(Box::new(()));
    }));
    let after = unwound.read();
    ctx.expect(
        outcome.is_err() && after.is_none(),
        "notice-unwind",
        format!("the registration survived an unwind: {after:?}"),
    );
    ctx.app.ui().set_toast_visible(false);
}

/// The editor of the running app as the lesson's library step drives it. `redirect` sends
/// the step's input to another tier.
struct LiveEditor<'a> {
    ui: &'a MainWindow,
    redirect: Option<&'static str>,
}

impl HistoryEditor for LiveEditor<'_> {
    fn tiers(&self) -> Vec<TierFace> {
        self.ui
            .global::<EditorModel>()
            .get_tiers()
            .iter()
            .map(|row| TierFace {
                name: row.name.to_string(),
                angle: row.angle_full.to_string(),
                indices: row.indices_full.to_string(),
            })
            .collect()
    }

    fn history(&self) -> (bool, bool) {
        let editor = self.ui.global::<EditorModel>();
        (editor.get_can_undo(), editor.get_can_redo())
    }

    fn type_angle(&mut self, tier: &str, angle: &str) -> Result<(), String> {
        let tier = self.redirect.unwrap_or(tier);
        let row = self
            .tiers()
            .iter()
            .position(|face| face.name == tier)
            .and_then(|row| i32::try_from(row).ok())
            .ok_or_else(|| format!("there is no tier {tier}"))?;
        self.ui
            .global::<EditorModel>()
            .invoke_inline_set_angle(row, angle.into());
        pump(300);
        Ok(())
    }

    fn wait_until_no_redo(&mut self) -> bool {
        let editor = self.ui.global::<EditorModel>();
        wait_until(Duration::from_secs(5), || !editor.get_can_redo())
    }
}

/// The lesson's own step, run on the real editor at its starting state
/// (Crown Main 36, Pavilion Main 40, one step undone). It refuses an input that reaches
/// another tier, passes for the Crown Main edit; Redo cannot bring the undone edit back and
/// one Undo returns to the restored step.
fn edit_after_undo_drops_the_redo(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let mut live = LiveEditor {
        ui: &ui,
        redirect: None,
    };
    let prepared = [
        ("Crown Main", "36"),
        ("Pavilion Main", "40"),
        ("Star", "16"),
    ]
    .iter()
    .try_for_each(|&(tier, angle)| live.type_angle(tier, angle));
    editor.invoke_undo();
    pump(300);
    let restored = live.tiers();
    if !ctx.expect(
        prepared.is_ok() && editor.get_can_redo(),
        "branch-start",
        format!("the starting state did not come up: {prepared:?}"),
    ) {
        return;
    }
    live.redirect = Some("Pavilion Main");
    let wrong = edit_after_undo(&mut live);
    ctx.expect(
        wrong
            .as_ref()
            .is_err_and(|why| why == "the edit also changed Pavilion Main"),
        "branch-wrong-tier",
        format!("an edit of another tier gave {wrong:?}"),
    );
    editor.invoke_undo();
    pump(300);
    live.redirect = None;
    let verdict = edit_after_undo(&mut live);
    ctx.expect(
        verdict.is_ok(),
        "branch-new-edit",
        format!("the lesson's step was refused: {verdict:?}"),
    );
    let branched = live.tiers();
    editor.invoke_redo();
    pump(300);
    ctx.expect(
        live.tiers() == branched,
        "branch-redo",
        "Redo changed the design after the new edit",
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        live.tiers() == restored,
        "branch-undo",
        "Undo did not return to the restored step",
    );
    ctx.check_health("edit after Undo");
}
