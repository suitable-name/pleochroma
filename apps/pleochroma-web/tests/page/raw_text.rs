//! Edit as Text: a comparison that is left or fails, drafts that must not land, and the lesson
//! through a real comparison and apply; the comparison's rows; and the
//! material a design file carries.

use pleochroma_editor::{
    guide::solving_events::RAW_TEXT_DIFF_SHOWN,
    raw_text::view::{KIND_PROBLEM, OTHER_DESIGN_TEXT, READY_SENTENCE, UNCHANGED_SENTENCE},
};
use pleochroma_web::{
    AppModel, BaselineModel, GuideModel, RawTextModel, TierTableModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{custom_material_store::encode, jobs::Lane, solve::SolveRequest};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, design_text, open},
    material_editor::{material, put_raw},
    stones::{CUSTOM_NAME, custom_stone},
    trials::waiting_jobs,
};

fn diff_events(page: &Page) -> usize {
    page.lesson_events()
        .iter()
        .filter(|event| *event == RAW_TEXT_DIFF_SHOWN)
        .count()
}

/// The dialog open on the text of the design, with the lesson's editing step open.
fn editing(page: &Page) {
    page.enter_lesson_step("solving-raw-text", "Edit the instructions as text");
    page.ui().global::<RawTextModel>().invoke_open();
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// How a comparison comes to nothing.
#[derive(Debug, Clone, Copy)]
enum Nothing {
    /// "Back to the Text" before the answer.
    Back,
    /// Escape before the answer.
    Escape,
    /// The compared file's solve fails.
    FailedSolve,
}

/// A comparison that is left before its answer, or that fails, shows no rows and
/// reports nothing.
#[test]
fn a_left_or_failed_comparison_is_not_reported() {
    for way in [Nothing::Back, Nothing::Escape, Nothing::FailedSolve] {
        Browser::new().page(|page| {
            open(page, &center_points(41.0));
            editing(page);
            // Figures posted during the pauses above (the Baseline's) are finished, or the
            // saved file's solve would wait behind them in the figures lane.
            page.wait_ms(1000);
            page.workers().finish_solves();
            let before = design_text(page);
            let model = page.ui().global::<RawTextModel>();
            // 0: the saved file, which the figures Worker has to solve first.
            model.invoke_compare(0);
            // The figures Worker starts with its first job and gets the solve once it has
            // loaded.
            let _ = page.workers().boot();
            match way {
                Nothing::Back => page.click("Back to the Text"),
                Nothing::Escape => page.press("Escape"),
                Nothing::FailedSolve => {
                    let (worker, _) = waiting_jobs(page, |request| {
                        matches!(request, SolveRequest::Solve)
                    })
                    .pop()
                    .unwrap_or_else(|| {
                        panic!(
                            "the saved file is being solved: figures lane runs {:?}, {:?}, {:?}",
                            page.running_job(Lane::Figures),
                            page.workers().alive(),
                            model.get_compare_summary()
                        )
                    });
                    page.workers().crash(worker, "boom");
                }
            }
            page.workers().finish_solves();
            page.wait_ms(300);
            assert_eq!(model.get_diff_rows().row_count(), 0, "{way:?}");
            assert_eq!(diff_events(page), 0, "{way:?}");
            assert_eq!(design_text(page), before, "{way:?}");
        });
    }
}

/// The text with the angle of the tier line named `name` replaced by 36 degrees, and that line
/// before and after.
pub fn crown_at_36(text: &str, name: &str) -> (String, String, String) {
    let mut changed = None;
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let mut words: Vec<&str> = line.split_whitespace().collect();
            if words.first() == Some(&"a") && words.contains(&name) {
                words[1] = "36.00000000";
                let new = words.join(" ");
                changed = Some((line.to_owned(), new.clone()));
                new
            } else {
                line.to_owned()
            }
        })
        .collect();
    let (old, new) = changed.expect("the tier has a line");
    (lines.join("\n"), old, new)
}

/// Types `text` into the dialog and lets its check run.
pub fn draft(page: &Page, text: &str) {
    let model = page.ui().global::<RawTextModel>();
    model.set_text(text.into());
    model.invoke_text_edited(text.into());
    page.wait_ms(1000);
}

fn crown_angle(page: &Page) -> f64 {
    let app = page.app();
    let design = &app.design.as_ref().expect("a design").session.design;
    design
        .tiers
        .iter()
        .find(|tier| tier.name == "Crown Main" || tier.name == "Crown_Main")
        .expect("a crown main")
        .angle_deg
}

/// Starts the lesson and takes its first step: Set as Baseline.
fn lesson_with_baseline(page: &Page) {
    let guide = page.ui().global::<GuideModel>();
    guide.invoke_start_guide("solving-raw-text".into());
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
    page.ui().global::<BaselineModel>().invoke_set_baseline();
    page.wait_ms(300);
    page.workers().finish_solves();
    if guide.get_step_index() == 0 {
        guide.invoke_next();
        page.settle();
    }
    assert_eq!(guide.get_step_index(), 1);
}

/// The lesson's own steps. A design never saved has no file to compare with; the
/// Baseline comparison shows the one changed line, once; Apply lands the typed angle; Undo
/// takes it back.
#[test]
fn the_raw_text_lesson_runs_through_a_real_comparison_and_apply() {
    Browser::new().page(|page| {
        lesson_with_baseline(page);
        let before = design_text(page);
        let guide = page.ui().global::<GuideModel>();
        let model = page.ui().global::<RawTextModel>();
        model.invoke_open();
        page.wait_ms(300);
        page.workers().finish_solves();
        let (edited, old_line, new_line) = crown_at_36(&model.get_text(), "Crown_Main");
        draft(page, &edited);

        // The saved file of a design that was never saved.
        model.invoke_compare(0);
        page.wait_ms(300);
        assert!(!model.get_compare_open());
        assert_eq!(diff_events(page), 0);

        model.invoke_compare(1);
        page.wait_ms(300);
        page.workers().finish_solves();
        let mut changed: Vec<String> = model
            .get_diff_rows()
            .iter()
            .filter(|row| row.old_line.is_empty() != row.new_line.is_empty())
            .map(|row| row.text.to_string())
            .collect();
        changed.sort();
        let mut expected = vec![old_line, new_line];
        expected.sort();
        assert_eq!(changed, expected);
        assert_eq!(diff_events(page), 1);

        page.click("Back to the Text");
        model.invoke_apply();
        page.wait_ms(300);
        // The step is done at once; 700 ms later the lesson moves on to the next one.
        assert!(guide.get_step_done(), "compared and applied");
        page.workers().finish_solves();
        page.wait_ms(1000);
        assert_eq!(guide.get_step_index(), 2);
        assert!((crown_angle(page) - 36.0).abs() < 1e-9);

        page.press("Ctrl+Z");
        page.wait_ms(300);
        page.workers().finish_solves();
        assert_eq!(design_text(page), before);
    });
}

/// Five tiers on a 96-tooth gear, all pinned to their file masts.
const FIXTURE: &str = "GemCad 5.0\n\
    g 96 0.0\n\
    y 4 y\n\
    I 1.54\n\
    H Test stone\n\
    a 0 0.32 n Table\n\
    a 34.5 0.59 0 24 48 72 n C1\n\
    a 41 0.67 12 36 60 84 n C2 G Cut to TCP\n\
    a -41 0.67 0 24 48 72 n P1\n\
    a -0 -0.88 n Culet\n\
    F Hand cut only\n";

/// The dialog open on the text of the open design.
pub fn open_text(page: &Page) {
    page.ui().global::<RawTextModel>().invoke_open();
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// "Compare With..." and then `source`.
pub fn compare_with(page: &Page, source: &str) {
    page.click_control("Compare With...");
    page.click_control(source);
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

#[test]
fn cancel_or_escape_from_comparison_choices_returns_to_the_working_text() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        open_text(page);
        let model = page.ui().global::<RawTextModel>();
        let original = design_text(page);
        let clean_text = model.get_text();
        assert!(!model.get_busy());
        assert_eq!(model.get_load_error().as_str(), "");
        assert_eq!(page.focused_label().as_deref(), Some("Cutting instructions as .asc text"));
        page.type_text("x");
        page.settle();
        assert_ne!(model.get_text(), clean_text, "the editor receives initial typing");

        for by_key in [false, true] {
            let unsaved = model.get_text();
            assert!(model.get_text_differs());
            page.click_control("Compare With...");
            page.settle();
            assert_eq!(page.focused_label().as_deref(), Some("Saved File on Disk"));
            assert_eq!(page.description_of("Cancel"), "Return to the text without comparing.");

            if by_key {
                page.press("Escape");
            } else {
                page.click_control("Cancel");
            }
            page.settle();
            assert!(model.get_is_open());
            assert!(!model.get_compare_open());
            assert!(!model.get_confirm_discard());
            assert_eq!(model.get_text(), unsaved);
            assert_eq!(page.control_enabled("Compare With..."), Some(true));
            assert_eq!(page.focused_label().as_deref(), Some("Cutting instructions as .asc text"));
            page.type_text("y");
            assert_ne!(model.get_text(), unsaved, "the editor receives the next keystroke");
        }
        assert_eq!(model.get_diff_rows().row_count(), 0);
        assert_eq!(diff_events(page), 0);
        assert_eq!(design_text(page), original);
    });
}

/// The comparison's rows: kind, both line numbers and the text.
fn diff_rows(page: &Page) -> Vec<(i32, String, String, String)> {
    page.ui()
        .global::<RawTextModel>()
        .get_diff_rows()
        .iter()
        .map(|row| {
            (
                row.kind,
                row.old_line.to_string(),
                row.new_line.to_string(),
                row.text.to_string(),
            )
        })
        .collect()
}

fn row(kind: i32, old: &str, new: &str, text: &str) -> (i32, String, String, String) {
    (kind, old.to_owned(), new.to_owned(), text.to_owned())
}

/// Identical texts keep every line and cannot be applied; runs of
/// two added and one removed line reach the list with both line numbers, three lines of
/// context, the folded rest and the direction of the labels. Fails with a local formatter or
/// swapped sides.
#[test]
fn the_comparison_rows_keep_numbers_context_and_direction() {
    Browser::new().page(|page| {
        page.resize(1600, 2400);
        page.drop_file("test.asc", FIXTURE.as_bytes().to_vec());
        page.wait_ms(300);
        page.workers().finish_solves();
        open_text(page);
        let model = page.ui().global::<RawTextModel>();
        let base: Vec<String> = model.get_text().lines().map(str::to_owned).collect();
        assert!(base.len() >= 10, "{base:?}");

        compare_with(page, "Baseline");
        let every: Vec<_> = base
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let number = (at + 1).to_string();
                row(0, &number, &number, line)
            })
            .collect();
        assert_eq!(diff_rows(page), every);
        assert_eq!(model.get_compare_summary(), "The two texts are identical.");
        assert!(!model.get_can_apply());
        page.click_control("Back to the Text");

        let mut edited = base.clone();
        edited.splice(1..2, ["two".to_owned(), "extra".to_owned()]);
        draft(page, &edited.join("\n"));
        compare_with(page, "Baseline");
        let label = page.baseline().expect("a Baseline is held").1.label;
        assert_eq!(
            diff_rows(page),
            [
                row(0, "1", "1", &base[0]),
                row(2, "2", "", &base[1]),
                row(1, "", "2", "two"),
                row(1, "", "3", "extra"),
                row(0, "3", "4", &base[2]),
                row(0, "4", "5", &base[3]),
                row(0, "5", "6", &base[4]),
                row(3, "", "", &format!("{} unchanged lines", base.len() - 5)),
            ]
        );
        assert_eq!(
            model.get_compare_summary().to_string(),
            format!(
                "2 lines added, 1 line removed, {} lines unchanged. Added lines are only in the \
                 text box, removed lines only in the Baseline of \"{label}\".",
                base.len() - 1
            )
        );
        assert!(page.has(&format!("Removed: {}", base[1])));
        assert!(page.has("Added: two") && page.has("Added: extra"));
    });
}

/// CRLF line ends are no change, a bad number is a red sentence with its line and no
/// Apply, and a valid change can be applied and reaches the design.
#[test]
fn the_check_of_the_typed_text_gives_the_shared_verdicts() {
    Browser::new().page(|page| {
        page.resize(1600, 2400);
        page.drop_file("test.asc", FIXTURE.as_bytes().to_vec());
        page.wait_ms(300);
        page.workers().finish_solves();
        open_text(page);
        let model = page.ui().global::<RawTextModel>();
        let base: Vec<String> = model.get_text().lines().map(str::to_owned).collect();
        let at = base
            .iter()
            .position(|line| line.starts_with("a ") && line.split_whitespace().any(|w| w == "C1"))
            .expect("the C1 line");
        let with_angle = |angle: &str| {
            let mut lines = base.clone();
            let mut words: Vec<&str> = base[at].split_whitespace().collect();
            words[1] = angle;
            lines[at] = words.join(" ");
            lines.join("\n")
        };

        draft(page, &base.join("\r\n"));
        assert_eq!(model.get_status(), UNCHANGED_SENTENCE);
        assert!(!model.get_can_apply());

        draft(page, &with_angle("x"));
        assert_eq!(model.get_status_kind(), KIND_PROBLEM);
        let status = model.get_status().to_string();
        assert!(
            status.starts_with(&format!("Line {}: ", at + 1)),
            "{status}"
        );
        assert!(!model.get_can_apply());

        draft(page, &with_angle("35.00000000"));
        assert_eq!(model.get_status(), READY_SENTENCE);
        assert!(model.get_can_apply());
        page.click_control("Apply");
        page.wait_ms(300);
        page.workers().finish_solves();
        let app = page.app();
        let design = &app.design.as_ref().expect("a design").session.design;
        assert!(
            design
                .tiers
                .iter()
                .any(|tier| (tier.angle_deg - 35.0).abs() < 1e-9)
        );
    });
}

/// The value of an `I` line.
fn index_on(line: &str) -> f64 {
    line.split_whitespace()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("no index in {line:?}"))
}

/// The text is written, and the saved file compared, with the material the design file
/// carries, also when the browser's library holds another material of that name. Fails when
/// both sides are written with the library's index. The control is the same file with an empty
/// library.
#[test]
fn the_text_is_written_with_the_material_the_design_file_carries() {
    for in_library in [false, true] {
        let mut browser = Browser::new();
        if in_library {
            browser.page(|_| put_raw(CUSTOM_NAME, &encode(&material(CUSTOM_NAME, 1.60))));
        }
        browser.page(|page| {
            page.resize(1600, 2400);
            open(page, &custom_stone(false));
            open_text(page);
            let model = page.ui().global::<RawTextModel>();
            let text = model.get_text().to_string();
            let line = text
                .lines()
                .find(|line| line.starts_with("I "))
                .expect("an index line");
            assert!(
                (index_on(line) - 1.768).abs() < 1e-3,
                "{in_library}: {line}"
            );

            compare_with(page, "Saved File on Disk");
            assert_eq!(
                model.get_compare_summary(),
                "The two texts are identical.",
                "{in_library}"
            );
            page.click_control("Back to the Text");

            // The saved file's side alone: the box now says another index.
            draft(page, &text.replace(line, "I 1.6"));
            compare_with(page, "Saved File on Disk");
            let rows = diff_rows(page);
            let removed: Vec<f64> = rows
                .iter()
                .filter(|row| row.0 == 2)
                .map(|row| index_on(&row.3))
                .collect();
            assert_eq!(removed.len(), 1, "{in_library}: {rows:?}");
            assert!((removed[0] - 1.768).abs() < 1e-3, "{in_library}: {rows:?}");
            assert!(page.has("Added: I 1.6"), "{in_library}: {rows:?}");
        });
    }
}

/// Whether a tier line of the `.asc` text stands at `degrees`, either side of the girdle.
fn has_angle(text: &str, degrees: f64) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("a")
            && words
                .next()
                .and_then(|word| word.parse::<f64>().ok())
                .is_some_and(|angle| (angle.abs() - degrees).abs() < 1e-6)
    })
}

fn finish_solves(page: &Page) {
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// The dialog open on the center-point design, after one edit that Undo takes back.
fn editing_after_an_edit(page: &Page) {
    open(page, &center_points(41.0));
    page.ui().global::<TierTableModel>().invoke_move_tier(0, 1);
    finish_solves(page);
    editing(page);
}

/// A draft of the crown tier in the box.
fn crown_draft(page: &Page) -> String {
    let text = page.ui().global::<RawTextModel>().get_text();
    let edited = text.replace("a 34.5 ", "a 36 ");
    assert_ne!(edited, text.as_str());
    draft(page, &edited);
    edited
}

/// Opens another design under the open dialog. The dialog keeps the keys, Ctrl+O included,
/// so the file is asked for as the menu bar does.
fn open_another(page: &Page) {
    page.pick_file("design.psdd", center_points(39.0).into_bytes());
    page.ui().global::<AppModel>().invoke_open_file();
    page.settle();
    if page.has("Discard") {
        page.click("Discard");
    }
    finish_solves(page);
}

/// Fails when the dialog keeps the text or the verdict of a design that is no longer open, or a
/// comparison of its text goes on waiting.
#[test]
fn edit_as_text_follows_another_design_and_ends_its_comparison() {
    // A text nobody edited is written again.
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        editing(page);
        open_another(page);
        let model = page.ui().global::<RawTextModel>();
        let text = model.get_text();
        assert!(has_angle(&text, 39.0) && !has_angle(&text, 41.0), "{text}");
        assert!(!model.get_text_differs());
    });
    // An edited one stays, says so, and is not compared.
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        editing(page);
        let edited = crown_draft(page);
        open_another(page);
        let model = page.ui().global::<RawTextModel>();
        assert_eq!(model.get_text(), edited.as_str());
        assert_eq!(model.get_status_kind(), KIND_PROBLEM);
        assert!(!model.get_can_apply());
        model.invoke_compare(0);
        finish_solves(page);
        assert!(!model.get_compare_open());
        assert!(!model.get_compare_busy());
        assert_eq!(
            page.toasts().pop().expect("a message").message,
            OTHER_DESIGN_TEXT
        );
    });
    // Undo and Redo change the verdict without a keystroke.
    Browser::new().page(|page| {
        editing_after_an_edit(page);
        let _ = crown_draft(page);
        let model = page.ui().global::<RawTextModel>();
        assert!(model.get_can_apply());
        page.ui().global::<AppModel>().invoke_undo();
        finish_solves(page);
        assert!(!model.get_can_apply());
        page.ui().global::<AppModel>().invoke_redo();
        finish_solves(page);
        assert!(model.get_can_apply());
    });
    // With no draft the text is that of the design now.
    Browser::new().page(|page| {
        editing_after_an_edit(page);
        let model = page.ui().global::<RawTextModel>();
        let before = model.get_text();
        page.ui().global::<AppModel>().invoke_undo();
        finish_solves(page);
        assert_ne!(model.get_text(), before);
        assert!(!model.get_text_differs());
    });
}

/// A draft that must not reach the design.
#[derive(Debug, Clone, Copy)]
enum Draft {
    /// Text that is no `.asc`.
    Malformed,
    /// A good text written before the design moved.
    Stale,
}

/// Apply of a malformed or a stale draft leaves the design alone and reports nothing.
#[test]
fn a_malformed_or_stale_draft_changes_nothing() {
    for kind in [Draft::Malformed, Draft::Stale] {
        Browser::new().page(|page| {
            open(page, &center_points(41.0));
            // An edit to undo later, which moves the design past the draft.
            page.ui().global::<TierTableModel>().invoke_move_tier(0, 1);
            page.wait_ms(300);
            page.workers().finish_solves();
            editing(page);
            let model = page.ui().global::<RawTextModel>();
            match kind {
                Draft::Malformed => draft(page, "a not-a-number"),
                Draft::Stale => {
                    let edited = model.get_text().replace("a 34.5 ", "a 36 ");
                    assert_ne!(edited, model.get_text().as_str());
                    draft(page, &edited);
                    page.ui().global::<AppModel>().invoke_undo();
                    page.wait_ms(300);
                    page.workers().finish_solves();
                }
            }
            let before = design_text(page);
            model.invoke_apply();
            page.wait_ms(300);
            page.workers().finish_solves();
            assert_eq!(design_text(page), before, "{kind:?}");
            assert!(model.get_is_open(), "{kind:?}");
            assert!(!model.get_can_apply(), "{kind:?}");
            assert_eq!(diff_events(page), 0, "{kind:?}");
        });
    }
}
