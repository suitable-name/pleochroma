mod system;

use crate::{
    AngleItem, CuttingTableModel, EditorModel, GuideModel, LibraryModel, MainWindow, ViewportModel,
    gui::{
        editor::details_text::shown_details,
        messages::MessageKind,
        show_toast,
        thread_start::{refusal_sentence, start_thread},
    },
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::fmt::Write as _;
use system::ClipboardError;
use tracing::info;

/// Copies `text` to the system clipboard.
///
/// Blocks for some milliseconds; callers on the UI thread use
/// [`copy_to_clipboard_with_toast`], which does the copy on a worker thread.
fn copy_to_clipboard(text: &str) -> Result<(), ClipboardError> {
    info!("Copying text to clipboard ({} bytes)", text.len());
    // UI harness builds never touch the owner's clipboard: the text is captured instead.
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::capture_clipboard_write(text) {
        return Ok(());
    }
    system::set_text(text)
}

/// The sentence for a copy that did not reach the system clipboard.
fn copy_failed_sentence(error: &ClipboardError) -> String {
    match error {
        #[cfg(any(not(windows), test))]
        ClipboardError::NoTool => {
            let mut sentence =
                "Could not copy to the clipboard: this system has no clipboard program.".to_owned();
            if cfg!(not(any(windows, target_os = "macos"))) {
                sentence.push_str(" Install xclip or wl-clipboard.");
            }
            sentence
        }
        ClipboardError::Failed(cause) => format!("Could not copy to the clipboard: {cause}"),
    }
}

/// The message that follows a copy: `success`, or why it failed.
fn copy_answer(copied: Result<(), ClipboardError>, success: String) -> (String, MessageKind) {
    match copied {
        Ok(()) => (success, MessageKind::Success),
        Err(error) => (copy_failed_sentence(&error), MessageKind::Error),
    }
}

/// Copies `text` to the system clipboard on a worker thread and then toasts the outcome on the
/// UI thread: `success_message`, or an error that names the cause. Returns immediately, so a
/// slow or wedged system clipboard can never freeze the window.
pub(in crate::gui) fn copy_to_clipboard_with_toast(
    ui: &MainWindow,
    text: String,
    success_message: String,
) {
    let ui_weak = ui.as_weak();
    let work = move || {
        let copied = copy_to_clipboard(&text);
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            let (sentence, kind) = copy_answer(copied, success_message);
            show_toast(&ui, &sentence, kind);
        });
    };
    #[cfg(feature = "ui-harness")]
    let work = crate::harness_support::captures::worker(work);
    if let Err(error) = start_thread("clipboard-copy", work) {
        let sentence = refusal_sentence("Could not copy to the clipboard", &error);
        show_toast(ui, &sentence, MessageKind::Error);
    }
}

/// The figures of the picture's face-up card as `metrics_copy_text` prints them, all of one
/// result.
struct MetricsFigures {
    /// The "Scored under ..." line of the result.
    scored_line: String,
    /// Brilliance, percent.
    brilliance: f32,
    /// Fire, percent; `None` when not measured.
    fire: Option<f32>,
    /// Scintillation, percent; `None` when not measured.
    scintillation: Option<f32>,
    /// Windowing, percent.
    windowing: f32,
    /// Extinction, percent.
    extinction: f32,
    /// Contrast, 0 to 100; `None` when not measured.
    contrast: Option<f32>,
    /// The "Light: ..." line of the result; empty when it has none.
    light_line: String,
    /// The ready-made Zones (ASET-style) line; empty when not measured.
    zones_line: String,
    /// The center of the face (reflection percent, static percent, light mix) once it is rated;
    /// `None` before.
    center: Option<(f32, f32, f32)>,
}

/// The Center figures the card copies: only what the person sees. The Center card belongs to the
/// Advanced interface and shows once the center is rated (a negative reflection means not rated),
/// so the Simple interface and an unrated center copy no Center lines.
fn shown_center(advanced: bool, figures: (f32, f32, f32)) -> Option<(f32, f32, f32)> {
    (advanced && figures.0 >= 0.0).then_some(figures)
}

/// The text the picture's face-up card copies: what the figures were scored under, then one line
/// per measured figure, the light and the Zones (ASET-style) lines when they are not empty and the
/// three Center lines once the center of the face is rated (the Center card copies the same text).
fn metrics_copy_text(figures: &MetricsFigures) -> String {
    let mut text = format!(
        "Optical Metrics:\n• {}\n• Brilliance: {:.1}%",
        figures.scored_line, figures.brilliance
    );
    if let Some(fire) = figures.fire {
        let _ = write!(text, "\n• Fire: {fire:.1}%");
    }
    if let Some(scintillation) = figures.scintillation {
        let _ = write!(text, "\n• Scintillation: {scintillation:.1}%");
    }
    let _ = write!(
        text,
        "\n• Windowing: {:.1}%\n• Extinction: {:.1}%",
        figures.windowing, figures.extinction
    );
    if let Some(contrast) = figures.contrast {
        let _ = write!(text, "\n• Contrast: {contrast:.1}");
    }
    if !figures.light_line.is_empty() {
        let _ = write!(text, "\n• {}", figures.light_line);
    }
    if !figures.zones_line.is_empty() {
        let _ = write!(text, "\n• {}", figures.zones_line);
    }
    if let Some((reflection, static_area, light_mix)) = figures.center {
        let _ = write!(
            text,
            "\n• Center Reflection: {reflection:.0}%\n• Center Static: {static_area:.0}%\n• Center Light Mix: {light_mix:.0}"
        );
    }
    text
}

/// Why the card's figures cannot be copied, `None` when they can.
fn copy_refusal(no_light: bool, failure: &str, measured: bool) -> Option<String> {
    if no_light {
        return Some("No light in this view to measure.".to_owned());
    }
    if !failure.is_empty() {
        return Some(failure.to_owned());
    }
    (!measured).then(|| "No figures to copy.".to_owned())
}

/// Wires the clipboard-copy callbacks: metrics, curve data, generic text, the Details window,
/// the cutting table and a single cutting row.
///
/// Each copy runs on a worker thread and toasts its own outcome; see
/// [`copy_to_clipboard_with_toast`].
pub(in crate::gui) fn setup_copy_callbacks(ui: &MainWindow) {
    let ui_weak_metrics = ui.as_weak();
    ui.global::<ViewportModel>().on_copy_metrics(move || {
        if let Some(ui) = ui_weak_metrics.upgrade() {
            let viewport = ui.global::<ViewportModel>();
            // Without light, or after a failed evaluation, there are no figures: the zeros
            // behind the notice are not copied. Before the first result of a stone the card
            // holds no measurement to copy.
            if let Some(sentence) = copy_refusal(
                viewport.get_figures_no_light(),
                &viewport.get_figures_failure(),
                viewport.get_figures_measured(),
            ) {
                show_toast(&ui, &sentence, MessageKind::Info);
                return;
            }
            // The Center of another stone is not on the card, so it is not copied either.
            let center_on_card = !viewport.get_center_stone().is_empty()
                && viewport.get_center_stone() == viewport.get_figures_stone();
            let contrast = viewport.get_contrast();
            let text = metrics_copy_text(&MetricsFigures {
                scored_line: viewport.get_figures_scored_line().to_string(),
                brilliance: viewport.get_brilliance_pct(),
                fire: viewport
                    .get_figures_fire_measured()
                    .then(|| viewport.get_fire_index()),
                scintillation: viewport
                    .get_figures_scintillation_measured()
                    .then(|| viewport.get_scintillation_pct()),
                windowing: viewport.get_windowing_pct(),
                extinction: viewport.get_extinction_pct(),
                contrast: (contrast >= 0.0).then_some(contrast),
                light_line: viewport.get_figures_light_line().to_string(),
                zones_line: viewport.get_aset_copy_text().to_string(),
                center: shown_center(
                    center_on_card && ui.global::<GuideModel>().invoke_shows_advanced(),
                    (
                        viewport.get_center_reflection_pct(),
                        viewport.get_center_static_pct(),
                        viewport.get_center_light_mix(),
                    ),
                ),
            });
            copy_to_clipboard_with_toast(
                &ui,
                text,
                "Optical metrics copied to clipboard!".to_owned(),
            );
        }
    });

    let ui_weak_copy = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_copy_text(move |text: SharedString| {
            if let Some(ui) = ui_weak_copy.upgrade() {
                copy_to_clipboard_with_toast(
                    &ui,
                    text.to_string(),
                    "Copied to clipboard!".to_owned(),
                );
            }
        });

    let ui_weak_details = ui.as_weak();
    ui.global::<EditorModel>().on_copy_details(move || {
        if let Some(ui) = ui_weak_details.upgrade() {
            copy_to_clipboard_with_toast(
                &ui,
                shown_details(&ui),
                "Details copied to the clipboard.".to_owned(),
            );
        }
    });

    // The Cutting Instructions page copies the rows it shows (the open design as edited, or the
    // library's), so it hands them over.
    let ui_weak_rows = ui.as_weak();
    ui.global::<CuttingTableModel>()
        .on_copy_rows(move |rows: ModelRc<AngleItem>| {
            if let Some(ui) = ui_weak_rows.upgrade() {
                copy_cutting_table(&ui, &rows);
            }
        });
    let ui_weak_row_of = ui.as_weak();
    ui.global::<CuttingTableModel>()
        .on_copy_row_of(move |rows: ModelRc<AngleItem>, idx: i32| {
            if let Some(ui) = ui_weak_row_of.upgrade() {
                copy_cutting_row(&ui, &rows, idx);
            }
        });
}

/// `text` as one cell of a pasted table: each tab and each line end becomes one space.
fn cell(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\t', '\r', '\n'], " ")
}

/// The cutting table's TSV text of `rows`: a header line, then one line per row.
fn cutting_table_text(rows: &[AngleItem]) -> String {
    let mut text = String::from("#\tFacet\tAngle\tIndex\tNotes\n");
    for row in rows {
        let _ = writeln!(
            text,
            "{}\t{}\t{}\t{}\t{}",
            row.order_idx + 1,
            // The label the table shows: the standard code.
            cell(&row.code),
            cell(&row.angle),
            cell(&row.index_val),
            cell(&row.notes)
        );
        // A concave tier's tool line follows its facet line, as on the
        // cutting sheet, so a pasted table does not silently lose it.
        if !row.second_line.is_empty() {
            let _ = writeln!(text, "\t{}", cell(&row.second_line));
        }
    }
    text
}

/// Copies `rows` as the cutting table's TSV text, see [`cutting_table_text`].
fn copy_cutting_table(ui: &MainWindow, rows: &ModelRc<AngleItem>) {
    let rows: Vec<AngleItem> = rows.iter().collect();
    let text = cutting_table_text(&rows);
    copy_to_clipboard_with_toast(ui, text, "Cutting instructions copied as TSV!".to_owned());
}

/// The row at `position` of `rows` as one line (and its tool line under it), and the message
/// that names it by the number on its card. `None` for a position outside the list.
fn copied_step(rows: &ModelRc<AngleItem>, position: i32) -> Option<(String, String)> {
    let row = usize::try_from(position)
        .ok()
        .and_then(|at| rows.row_data(at))?;
    let mut text = format!(
        "Facet: {}, Angle: {}, Index: {}, Notes: {}",
        cell(&row.code),
        cell(&row.angle),
        cell(&row.index_val),
        cell(&row.notes)
    );
    if !row.second_line.is_empty() {
        let _ = write!(text, "\nTool: {}", cell(&row.second_line));
    }
    Some((text, format!("Copied step {}.", row.order_idx + 1)))
}

/// Copies the row at `position` of `rows`; nothing for a position outside the list.
fn copy_cutting_row(ui: &MainWindow, rows: &ModelRc<AngleItem>, position: i32) {
    if let Some((text, message)) = copied_step(rows, position) {
        copy_to_clipboard_with_toast(ui, text, message);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ClipboardError, MetricsFigures, cell, copied_step, copy_answer, copy_refusal,
        copy_to_clipboard_with_toast, cutting_table_text, metrics_copy_text, shown_center,
    };
    use crate::{AngleItem, MainWindow, MessageModel, gui::messages::MessageKind};
    use slint::{ComponentHandle, ModelRc, VecModel};

    /// Fails when text or message come from anything but the row at the position, or the number
    /// from anything but the row itself.
    #[test]
    fn a_copied_step_carries_the_number_on_its_card() {
        let row = |order_idx, code: &str| AngleItem {
            order_idx,
            code: code.into(),
            ..AngleItem::default()
        };
        let rows = ModelRc::new(VecModel::from(vec![
            row(0, "P1"),
            row(1, "P2"),
            AngleItem {
                angle: "41.00°".into(),
                index_val: "3, 9".into(),
                notes: "Meet P1".into(),
                second_line: "V 90".into(),
                ..row(3, "C1")
            },
        ]));
        assert_eq!(
            copied_step(&rows, 2),
            Some((
                "Facet: C1, Angle: 41.00°, Index: 3, 9, Notes: Meet P1\nTool: V 90".to_owned(),
                "Copied step 4.".to_owned()
            ))
        );
        let (text, message) = copied_step(&rows, 0).expect("the first row");
        assert!(!text.contains("Tool:"), "{text}");
        assert_eq!(message, "Copied step 1.");
        assert_eq!(copied_step(&rows, 3), None);
        assert_eq!(copied_step(&rows, -1), None);
    }

    /// A pasted table keeps four tabs per line whatever the texts hold.
    #[test]
    fn a_note_with_a_tab_stays_in_its_column() {
        let row = AngleItem {
            order_idx: 0,
            code: "P\t1".into(),
            angle: "41.00°".into(),
            index_val: "3, 9".into(),
            notes: "a\tb\r\nc\nd\re".into(),
            second_line: "V\t90".into(),
            ..AngleItem::default()
        };
        let header = "#\tFacet\tAngle\tIndex\tNotes\n";
        assert_eq!(
            cutting_table_text(std::slice::from_ref(&row)),
            format!("{header}1\tP 1\t41.00°\t3, 9\ta b c d e\n\tV 90\n")
        );
        assert_eq!(cutting_table_text(&[]), header);
        let plain = AngleItem {
            second_line: "".into(),
            ..row
        };
        assert_eq!(cutting_table_text(&[plain]).lines().count(), 2);
    }

    #[test]
    fn a_cell_holds_no_tab_and_no_line_end() {
        for (text, expected) in [
            ("a\tb", "a b"),
            ("a\r\nb", "a b"),
            ("a\rb", "a b"),
            ("a\nb", "a b"),
            ("a\n\nb", "a  b"),
            ("", ""),
            ("a b", "a b"),
        ] {
            assert_eq!(cell(text), expected, "{text:?}");
        }
        let rows = ModelRc::new(VecModel::from(vec![AngleItem {
            notes: "a\tb".into(),
            ..AngleItem::default()
        }]));
        let (text, _) = copied_step(&rows, 0).expect("the row");
        assert!(text.ends_with("Notes: a b"), "{text}");
    }

    /// Fails when a view without figures does not say why, in the order of the card.
    #[test]
    fn the_copy_says_why_there_is_nothing_to_copy() {
        const NO_LIGHT: &str = "No light in this view to measure.";
        const WAITS: &str = "The figures wait for a free worker thread.";
        let cases = [
            ((true, "x", true), Some(NO_LIGHT)),
            ((true, "", false), Some(NO_LIGHT)),
            ((false, WAITS, false), Some(WAITS)),
            ((false, "", false), Some("No figures to copy.")),
            ((false, "", true), None),
        ];
        for ((no_light, failure, measured), sentence) in cases {
            assert_eq!(
                copy_refusal(no_light, failure, measured).as_deref(),
                sentence,
                "{no_light} {failure:?} {measured}"
            );
        }
    }

    fn figures() -> MetricsFigures {
        MetricsFigures {
            scored_line: "Scored under Light Tent, no head shadow".to_owned(),
            brilliance: 62.1,
            fire: Some(7.3),
            scintillation: Some(61.2),
            windowing: 9.0,
            extinction: 28.9,
            contrast: Some(27.3),
            light_line: "Light: Brilliance 62.1 % + Glare 4.0 % = Brightness 66.1 %".to_owned(),
            zones_line: "Zones (ASET-style): Red 44.0%".to_owned(),
            center: None,
        }
    }

    #[test]
    fn the_copy_text_carries_every_figure_of_the_card() {
        assert_eq!(
            metrics_copy_text(&figures()),
            "Optical Metrics:\n• Scored under Light Tent, no head shadow\n• Brilliance: 62.1%\n• Fire: 7.3%\n• Scintillation: 61.2%\n• Windowing: 9.0%\n• Extinction: 28.9%\n• Contrast: 27.3\n• Light: Brilliance 62.1 % + Glare 4.0 % = Brightness 66.1 %\n• Zones (ASET-style): Red 44.0%"
        );
    }

    /// Fails when the first bullet is not the scored line, the light line does not follow
    /// Contrast, a Center line is not among the last three, or a measured zero is left out.
    #[test]
    fn the_copy_text_starts_with_scored_under_and_ends_with_center() {
        let text = metrics_copy_text(&MetricsFigures {
            fire: Some(0.0),
            center: Some((31.4, 22.0, 57.6)),
            ..figures()
        });
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "• Scored under Light Tent, no head shadow");
        assert_eq!(lines[3], "• Fire: 0.0%");
        assert_eq!(
            lines[7..],
            [
                "• Contrast: 27.3",
                "• Light: Brilliance 62.1 % + Glare 4.0 % = Brightness 66.1 %",
                "• Zones (ASET-style): Red 44.0%",
                "• Center Reflection: 31%",
                "• Center Static: 22%",
                "• Center Light Mix: 58",
            ]
        );
    }

    /// The Center card copies its three figures with the face-up ones.
    #[test]
    fn the_copy_text_carries_the_center_figures_once_they_are_rated() {
        let text = metrics_copy_text(&MetricsFigures {
            center: Some((31.4, 22.0, 57.6)),
            ..figures()
        });
        assert!(
            text.ends_with(
                "• Center Reflection: 31%\n• Center Static: 22%\n• Center Light Mix: 58"
            ),
            "{text}"
        );
        assert!(!metrics_copy_text(&figures()).contains("Center"));
    }

    /// The copy carries what the person sees, so the Simple interface
    /// and an unrated center copy no Center lines.
    #[test]
    fn the_center_lines_are_copied_only_in_the_advanced_interface_once_rated() {
        let rated = (31.4, 22.0, 57.6);
        assert_eq!(shown_center(true, rated), Some(rated));
        assert_eq!(
            shown_center(false, rated),
            None,
            "Simple shows no Center card"
        );
        assert_eq!(shown_center(true, (-1.0, 0.0, 0.0)), None, "not rated yet");
    }

    #[test]
    fn the_copy_text_leaves_out_what_is_not_measured() {
        let text = metrics_copy_text(&MetricsFigures {
            fire: None,
            scintillation: None,
            contrast: None,
            light_line: String::new(),
            zones_line: String::new(),
            ..figures()
        });
        assert_eq!(
            text,
            "Optical Metrics:\n• Scored under Light Tent, no head shadow\n• Brilliance: 62.1%\n• Windowing: 9.0%\n• Extinction: 28.9%"
        );
    }

    #[test]
    fn a_failed_copy_names_its_cause() {
        let success = "Copied to clipboard!";
        let answer = |copied| copy_answer(copied, success.to_owned());
        assert_eq!(answer(Ok(())), (success.to_owned(), MessageKind::Success));
        assert_eq!(
            answer(Err(ClipboardError::Failed(
                "wl-copy: exited with exit status: 1".into()
            ))),
            (
                "Could not copy to the clipboard: wl-copy: exited with exit status: 1".to_owned(),
                MessageKind::Error
            )
        );
        let mut none =
            "Could not copy to the clipboard: this system has no clipboard program.".to_owned();
        if cfg!(not(any(windows, target_os = "macos"))) {
            none.push_str(" Install xclip or wl-clipboard.");
        }
        assert_eq!(
            answer(Err(ClipboardError::NoTool)),
            (none, MessageKind::Error)
        );
    }

    #[test]
    fn a_refused_copy_thread_is_told_at_once() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window is built");
            let fault = crate::harness_support::refuse_next_thread("clipboard-copy");
            copy_to_clipboard_with_toast(&ui, "x".into(), "Copied to clipboard!".into());
            assert!(fault.reached());
            assert_eq!(
                ui.get_toast_message(),
                "Could not copy to the clipboard: the worker thread could not be created (refused by the UI harness)."
            );
            assert_eq!(ui.global::<MessageModel>().get_kind(), "error");
        });
    }
}
