//! The text the Details window's Copy button puts on the clipboard: what the window shows, part
//! for part, under the window's captions.

use crate::{DeepSolveTierRow, EditorModel, MainWindow};
use slint::{ComponentHandle, Model, SharedString};
use std::fmt::Write as _;

/// The words of the window's `StaleBadge`.
const STALE: &str = "Stale: Design Changed";

/// What the Details window shows, in its order.
#[derive(Default)]
struct Details {
    status: String,
    deep_solve: Option<ResultLine>,
    optimize: Option<ResultLine>,
    tier_rows: Vec<DeepSolveTierRow>,
    warnings: Vec<String>,
    rough_fit: String,
    material: String,
    saved_to: String,
}

/// The line of a Deep Solve or Optimize run, and whether the design changed after it.
struct ResultLine {
    text: String,
    stale: bool,
}

/// A result line under its caption, followed by the badge's words when it is stale.
fn result_part(caption: &str, line: &ResultLine) -> String {
    let mut part = format!("{caption}\n{}", line.text);
    if line.stale {
        let _ = write!(part, "\n{STALE}");
    }
    part
}

/// The copied text: "Editor Details", then each part that is not empty, one blank line apart, with
/// no line break at the end. "Nothing to report." closes it when the saved path is all there is
/// besides the heading, or when there is nothing at all.
fn details_text(details: &Details) -> String {
    let mut parts = vec!["Editor Details".to_owned()];
    if !details.status.is_empty() {
        parts.push(details.status.clone());
    }
    if let Some(line) = &details.deep_solve {
        parts.push(result_part("Deep Solve", line));
    }
    if let Some(line) = &details.optimize {
        parts.push(result_part("Optimize", line));
    }
    if !details.tier_rows.is_empty() {
        let mut part = "Deep Solve: Per-Tier Mast Comparison".to_owned();
        for row in &details.tier_rows {
            let name = if row.name.is_empty() {
                "(unnamed)"
            } else {
                row.name.as_str()
            };
            let _ = write!(
                part,
                "\n{} {name}: before {}, after {}, delta {}",
                row.tier_number, row.before_mast, row.after_mast, row.delta
            );
        }
        parts.push(part);
    }
    if !details.warnings.is_empty() {
        let mut part = format!("Manufacturability ({})", details.warnings.len());
        for warning in &details.warnings {
            let _ = write!(part, "\n- {warning}");
        }
        parts.push(part);
    }
    if !details.rough_fit.is_empty() {
        parts.push(format!("Rough Fit\n{}", details.rough_fit));
    }
    if !details.material.is_empty() {
        parts.push(details.material.clone());
    }
    // The saved path is a fact beside the sentence, not a message.
    let nothing = parts.len() == 1;
    if !details.saved_to.is_empty() {
        parts.push(format!("Last Saved To\n{}", details.saved_to));
    }
    if nothing {
        parts.push("Nothing to report.".to_owned());
    }
    parts.join("\n\n")
}

/// The text of what the Details window of `ui` shows now.
pub(in crate::gui) fn shown_details(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    // A run without a text yet has no line to copy.
    let line = |text: SharedString, stale: bool| {
        (!text.is_empty()).then(|| ResultLine {
            text: text.to_string(),
            stale,
        })
    };
    details_text(&Details {
        status: editor.get_status_text().to_string(),
        deep_solve: line(
            editor.get_deep_solve_status(),
            editor.get_deep_solve_stale() && !editor.get_deep_solve_running(),
        ),
        optimize: line(
            editor.get_optimize_status(),
            editor.get_optimize_stale() && !editor.get_optimize_running(),
        ),
        tier_rows: editor.get_deep_solve_tier_rows().iter().collect(),
        warnings: editor
            .get_manufacturability_warnings()
            .iter()
            .map(|warning| warning.to_string())
            .collect(),
        rough_fit: editor.get_preform_fit_warning().to_string(),
        material: editor.get_material_suggestion_text().to_string(),
        saved_to: editor.get_last_saved_path().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{Details, ResultLine, details_text, shown_details};
    use crate::{DeepSolveTierRow, EditorModel, MainWindow};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

    /// The text of [`all_parts`].
    const ALL_PARTS: &str = "Editor Details\n\n\
        Closed solid.\n\n\
        Deep Solve\nDeep Solve: accepted\nStale: Design Changed\n\n\
        Optimize\nBest 82 %\n\n\
        Deep Solve: Per-Tier Mast Comparison\n\
        #5 P2: before 0.6123, after 0.6150, delta +0.0027\n\
        #6 (unnamed): before 0.5000, after 0.4990, delta -0.0010\n\n\
        Manufacturability (3)\n- a\n- b\n- c\n\n\
        Rough Fit\nToo deep\n\n\
        Set material to Quartz?\n\n\
        Last Saved To\na.psdd";

    fn row(tier: &str, name: &str, before: &str, after: &str, delta: &str) -> DeepSolveTierRow {
        DeepSolveTierRow {
            tier_number: tier.into(),
            name: name.into(),
            before_mast: before.into(),
            after_mast: after.into(),
            delta: delta.into(),
        }
    }

    fn rows() -> Vec<DeepSolveTierRow> {
        vec![
            row("#5", "P2", "0.6123", "0.6150", "+0.0027"),
            row("#6", "", "0.5000", "0.4990", "-0.0010"),
        ]
    }

    fn result(text: &str, stale: bool) -> ResultLine {
        ResultLine {
            text: text.to_owned(),
            stale,
        }
    }

    fn all_parts() -> Details {
        Details {
            status: "Closed solid.".to_owned(),
            deep_solve: Some(result("Deep Solve: accepted", true)),
            optimize: Some(result("Best 82 %", false)),
            tier_rows: rows(),
            warnings: ["a", "b", "c"].map(str::to_owned).to_vec(),
            rough_fit: "Too deep".to_owned(),
            material: "Set material to Quartz?".to_owned(),
            saved_to: "a.psdd".to_owned(),
        }
    }

    /// Fails when a warning, a table row or a caption of the window is missing from the copy.
    #[test]
    fn the_copy_has_every_warning_and_every_row() {
        assert_eq!(details_text(&all_parts()), ALL_PARTS);
    }

    /// Fails when a missing part leaves a blank line behind, or the closing sentence is wrong.
    #[test]
    fn an_empty_window_copies_nothing_to_report() {
        let cases = [
            (Details::default(), "Editor Details\n\nNothing to report."),
            (
                Details {
                    status: "Closed solid.".to_owned(),
                    ..Details::default()
                },
                "Editor Details\n\nClosed solid.",
            ),
            (
                Details {
                    saved_to: "a.psdd".to_owned(),
                    ..Details::default()
                },
                "Editor Details\n\nLast Saved To\na.psdd\n\nNothing to report.",
            ),
            (
                Details {
                    warnings: vec!["a".to_owned()],
                    ..Details::default()
                },
                "Editor Details\n\nManufacturability (1)\n- a",
            ),
            (
                Details {
                    optimize: Some(result("Best 82 %", true)),
                    ..Details::default()
                },
                "Editor Details\n\nOptimize\nBest 82 %\nStale: Design Changed",
            ),
        ];
        for (details, expected) in cases {
            assert_eq!(details_text(&details), expected);
        }
    }

    /// Fails when a property is not read, or not under the condition the window shows it by.
    #[test]
    fn the_details_are_read_from_the_model() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let editor = ui.global::<EditorModel>();
            editor.set_status_text("Closed solid.".into());
            editor.set_deep_solve_status("Deep Solve: accepted".into());
            editor.set_deep_solve_stale(true);
            editor.set_deep_solve_running(false);
            editor.set_optimize_status("Best 82 %".into());
            editor.set_optimize_stale(false);
            editor.set_optimize_running(false);
            editor.set_deep_solve_tier_rows(ModelRc::new(VecModel::from(rows())));
            let warnings: Vec<SharedString> = vec!["a".into(), "b".into(), "c".into()];
            editor.set_manufacturability_warnings(ModelRc::new(VecModel::from(warnings)));
            editor.set_preform_fit_warning("Too deep".into());
            editor.set_material_suggestion_text("Set material to Quartz?".into());
            editor.set_last_saved_path("a.psdd".into());
            assert_eq!(shown_details(&ui), ALL_PARTS);

            editor.set_optimize_stale(true);
            let stale = ALL_PARTS.replace("Best 82 %", "Best 82 %\nStale: Design Changed");
            assert_eq!(shown_details(&ui), stale);
            editor.set_optimize_running(true);
            assert_eq!(shown_details(&ui), ALL_PARTS);

            editor.set_deep_solve_running(true);
            let running = ALL_PARTS.replace("\nStale: Design Changed", "");
            assert_eq!(shown_details(&ui), running);

            editor.set_deep_solve_status("".into());
            editor.set_deep_solve_running(false);
            editor.set_deep_solve_hint("Enter the figures".into());
            let no_deep = running.replace("Deep Solve\nDeep Solve: accepted\n\n", "");
            assert_eq!(shown_details(&ui), no_deep);

            editor.set_optimize_status("".into());
            let neither = no_deep.replace("Optimize\nBest 82 %\n\n", "");
            assert_eq!(shown_details(&ui), neither);
        });
    }
}
