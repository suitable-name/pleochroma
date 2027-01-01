//! What the view card says about one accepted result: its line under the title, which title
//! it carries, whether it has no light and which stone it describes.
//!
//! Everything comes from the result, never from the lighting or the row of the moment.

use crate::{
    MainWindow, ViewportModel,
    bridge::render_thread::ViewFigures,
    gui::light_rows::{changed_light, changed_notes},
};
use pleochroma_editor::rating::{
    FigureReadout, MeasuredView, caption_material_suffix, figure_readout, popover_light_sentence,
    scored_under_caption, scored_under_line,
};
use slint::ComponentHandle;

/// What one result was scored under: the lighting's name, the head shadow, whether the
/// view was rated as table-up and whether it gave figures.
#[derive(Clone, Copy)]
struct Scored<'a> {
    lighting: &'a str,
    head_deg: Option<f32>,
    table_up: bool,
    measured: bool,
}

/// The card's words for one result.
#[derive(Debug, PartialEq, Eq)]
struct CardWords {
    /// The line under the title; empty without a lighting, without light and without
    /// figures.
    caption: String,
    /// The caption's facts as the first line of the copied text; empty where the caption is.
    scored_line: String,
    /// "FACE-UP" (true) or "THIS VIEW".
    table_up: bool,
    /// The lighting gives white paper no light: one sentence in place of the figures.
    no_light: bool,
    /// The popover's sentence about white paper; empty under the grading tray, without a
    /// lighting and without light.
    light_note: &'static str,
}

/// The words for a result. `scored` is `None` before the first evaluation, `material` the
/// traced material's name and `own` that of the shown library design's own material (`None`
/// for every other stone, which gets no ending).
fn card_words(
    no_light: bool,
    scored: Option<Scored<'_>>,
    material: Option<&str>,
    own: Option<&str>,
) -> CardWords {
    let table_up = scored.is_none_or(|scored| scored.table_up);
    let ending = match (own, material) {
        (Some(own), Some(material)) if own != material => caption_material_suffix(material),
        _ => String::new(),
    };
    // Nothing was scored without light or without figures: no line names a lighting then.
    let lit = scored.filter(|scored| !no_light && scored.measured);
    let caption = lit.map_or_else(String::new, |scored| {
        scored_under_caption(scored.lighting, scored.head_deg) + &ending
    });
    let scored_line = lit.map_or_else(String::new, |scored| {
        scored_under_line(scored.lighting, scored.head_deg) + &ending
    });
    let light_note = lit.map_or("", |scored| popover_light_sentence(scored.lighting));
    CardWords {
        caption,
        scored_line,
        table_up,
        no_light,
        light_note,
    }
}

#[cfg(test)]
thread_local! {
    /// How often this thread worked out a readout (a test seam).
    static READOUTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// What the card says beside its rows of `figures`: the head's part of the dark face, the
/// block "Where the light goes", with the head the figures were scored with, and the rows the
/// popover shows for comparison.
fn readout_of(figures: &ViewFigures) -> FigureReadout {
    #[cfg(test)]
    {
        READOUTS.set(READOUTS.get() + 1);
    }
    let metrics = &figures.metrics;
    figure_readout(&MeasuredView {
        active: metrics.active_energy.as_ref(),
        budget: metrics.budget.as_ref(),
        appearance: metrics.appearance.as_ref(),
        ladder: metrics.ladder.as_ref(),
        head_deg: figures
            .scored_under
            .as_deref()
            .and_then(|under| under.head_deg),
        fire_unpaired_pct: metrics.fire_unpaired_pct,
        fire_spread_deg: metrics.fire_spread_deg,
        rock_difference: metrics.rock_difference,
    })
}

/// Puts the words of `figures` on the card.
pub(super) fn push_card_words(ui: &MainWindow, figures: &ViewFigures) {
    let scored = figures.scored_under.as_deref().map(|under| Scored {
        lighting: &under.lighting_label,
        head_deg: under.head_deg,
        table_up: under.table_up,
        measured: figures.metrics.measured,
    });
    let words = card_words(
        figures.lacks_reference(),
        scored,
        figures.material.as_deref(),
        figures.own_material.as_deref(),
    );
    let viewport = ui.global::<ViewportModel>();
    viewport.set_figures_no_light(words.no_light);
    viewport.set_figures_failure(figures.failure.as_deref().unwrap_or_default().into());
    viewport.set_figures_table_up(words.table_up);
    viewport.set_figures_caption(words.caption.into());
    viewport.set_figures_light_note(words.light_note.into());
    viewport.set_figures_stone(figures.stone.as_deref().unwrap_or_default().into());
    let readout = readout_of(figures);
    let metrics = &figures.metrics;
    let measured = metrics.measured && !words.no_light;
    viewport.set_figures_measured(measured);
    viewport.set_figures_fire_measured(measured && metrics.fire_measured);
    viewport
        .set_figures_scintillation_measured(measured && metrics.fire_and_scintillation_measured);
    viewport.set_figures_scored_line(words.scored_line.into());
    viewport.set_figures_light_line(readout.copy_light_line.into());
    viewport.set_figures_extinction_note(readout.extinction_note.into());
    if let Some(light) = changed_light(&viewport.get_figures_light(), &readout.light) {
        viewport.set_figures_light(light);
    }
    if let Some(notes) = changed_notes(&viewport.get_figures_comparison(), &readout.comparison) {
        viewport.set_figures_comparison(notes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::ViewScoredUnder;
    use pleochroma::{
        color::metrics::{FaceAppearance, GemOpticalMetrics, HeadLadder, LightBudget},
        observation::{ObservationReason, ObservationStatus},
    };
    use pleochroma_editor::rating::LightView;
    use std::sync::Arc;

    /// One result: 23 % of the light kept back by the head, `dark_by_head` % of the face
    /// reading dark for it.
    fn result(dark_by_head: Option<f32>) -> ViewFigures {
        ViewFigures {
            request: 1,
            metrics: GemOpticalMetrics {
                brilliance_pct: 40.0,
                fire_index: 0.0,
                scintillation_pct: 0.0,
                windowing_pct: 10.0,
                extinction_pct: 30.0,
                doubling_arcmin: 0.0,
                aset: None,
                measured: true,
                fire_and_scintillation_measured: false,
                fire_measured: false,
                fire_unpaired_pct: None,
                fire_spread_deg: None,
                rock_difference: None,
                status: Some(ObservationStatus::Measured),
                active_energy: None,
                budget: Some(LightBudget {
                    brilliance_pct: 40.0,
                    glare_pct: 5.0,
                    head_shadow_pct: 23.0,
                    leak_pct: 30.0,
                    dark_sky_pct: 2.0,
                    unresolved_pct: 0.0,
                    samples: 1,
                }),
                appearance: dark_by_head.map(|extinct_by_head_pct| FaceAppearance {
                    lit_pct: 60.0,
                    window_pct: 10.0,
                    extinct_pct: 30.0,
                    extinct_by_head_pct,
                }),
                ladder: None,
            },
            scored_under: Some(Arc::new(ViewScoredUnder {
                lighting_label: "the grading tray".to_owned(),
                head_deg: Some(16.0),
                has_budget: true,
                table_up: true,
            })),
            material: None,
            own_material: None,
            stone: None,
            failure: None,
        }
    }

    /// Fails when a result delivered again writes the card again, or a newer one does not.
    #[test]
    fn the_card_is_written_once_for_a_result() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let receive = super::super::view_receiver();
            let brilliance = || ui.global::<ViewportModel>().get_brilliance_pct().to_bits();
            READOUTS.set(0);

            receive(&ui, result(Some(7.0)));
            ui.global::<ViewportModel>().set_brilliance_pct(-5.0);
            receive(&ui, result(Some(7.0)));
            assert_eq!(brilliance(), (-5.0_f32).to_bits());

            let next = ViewFigures {
                request: 2,
                ..result(Some(7.0))
            };
            receive(&ui, next);
            assert_eq!(brilliance(), 40.0_f32.to_bits());
            assert_eq!(READOUTS.get(), 2);
        });
    }

    /// Fails when the window keeps the figures or the sentence of an older result.
    #[test]
    fn a_failure_replaces_the_figures_and_keeps_the_title_of_its_view() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            const SENTENCE: &str = "The figures of this view could not be computed.";
            let ui = MainWindow::new().expect("a window");
            let mut failed = ViewFigures {
                request: 2,
                failure: Some(SENTENCE.into()),
                scored_under: Some(Arc::new(ViewScoredUnder {
                    lighting_label: String::new(),
                    head_deg: None,
                    has_budget: false,
                    table_up: false,
                })),
                ..result(None)
            };
            failed.metrics.measured = false;
            failed.metrics.budget = None;
            failed.metrics.status = Some(ObservationStatus::Failed(
                ObservationReason::SolverFailed,
            ));
            let shown = |figures: &ViewFigures| {
                push_card_words(&ui, figures);
                let model = ui.global::<ViewportModel>();
                assert!(!model.get_figures_no_light());
                (
                    model.get_figures_failure().to_string(),
                    model.get_figures_measured(),
                    model.get_figures_table_up(),
                    model.get_figures_caption().to_string(),
                )
            };
            let good = (
                String::new(),
                true,
                true,
                "Under the grading tray, head shadow 16\u{b0}".to_owned(),
            );
            assert_eq!(shown(&result(Some(7.0))), good);
            assert_eq!(
                shown(&failed),
                (SENTENCE.to_owned(), false, false, String::new())
            );
            assert_eq!(shown(&result(Some(7.0))), good);
        });
    }

    /// Fails when the Extinction sentence takes the budget's head shadow, or an unknown
    /// share is written as a figure.
    #[test]
    fn the_extinction_sentence_is_the_face_share() {
        let shown = readout_of(&result(Some(7.0)));
        assert_eq!(
            shown.extinction_note,
            "7 % of the face shows your own shadow."
        );
        let LightView::Budget { shares, .. } = shown.light.view else {
            panic!("{:?}", shown.light.view);
        };
        assert_eq!(
            shares[2].to_bits(),
            23.0_f32.to_bits(),
            "the light kept back"
        );
        assert_eq!(
            readout_of(&result(Some(0.0))).extinction_note,
            "0 % of the face shows your own shadow."
        );
        assert_eq!(readout_of(&result(None)).extinction_note, "");
    }

    /// The popover's own two values of one result. Fails when the sentence follows
    /// anything but the lighting of the result, stays on a view without light, or when the
    /// comparison rows are not those of the result's ladder.
    #[test]
    fn the_popover_values_follow_the_result() {
        const SENTENCE: &str =
            "In this light 100 % is a sheet of white paper lying where the tray is.";
        let tent = under("Light Tent", Some(16.0), false);
        assert_eq!(
            card_words(false, Some(tent), None, None).light_note,
            SENTENCE
        );
        assert_eq!(card_words(true, Some(tent), None, None).light_note, "");
        let tray = under("the grading tray", Some(16.0), true);
        assert_eq!(card_words(false, Some(tray), None, None).light_note, "");
        assert_eq!(card_words(false, None, None, None).light_note, "");

        let mut measured = result(None);
        measured.metrics.ladder = Some(HeadLadder {
            brilliance: [40.0; 5],
            glare: [4.0; 5],
            sky_brightness: [61.0, 55.0, 48.0],
        });
        let rows = readout_of(&measured).comparison;
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].0,
            "Other skies: even 61 % \u{b7} fading 55 % \u{b7} brightest at 45\u{b0} 48 %"
        );
        assert_eq!(
            readout_of(&result(None)).comparison,
            [] as [(String, String); 0]
        );
        // The result's own three figures follow, a measured zero among them.
        measured.metrics.rock_difference = Some(14.0);
        measured.metrics.fire_unpaired_pct = Some(0.0);
        measured.metrics.fire_spread_deg = Some(1.25);
        let with_fire = readout_of(&measured).comparison;
        let texts: Vec<&str> = with_fire.iter().skip(1).map(|row| row.0.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Rock difference 14",
                "Fire not judged 0 %",
                "Mean color spread 1.25\u{b0}",
            ]
        );
        // A ladder left on figures without measured light shows nothing.
        measured.metrics.budget = None;
        assert_eq!(
            readout_of(&measured).comparison,
            [] as [(String, String); 0]
        );
    }

    const fn under(lighting: &str, head_deg: Option<f32>, table_up: bool) -> Scored<'_> {
        Scored {
            lighting,
            head_deg,
            table_up,
            measured: true,
        }
    }

    /// The caption, the title and the material ending of one result.
    /// Fails when the card names no head, when a design in its own material or a stone without
    /// one gets an ending, or when a result without light carries a caption.
    #[test]
    fn the_words_follow_the_result() {
        let tent = under("Light Tent", Some(16.0), false);
        let words = card_words(false, Some(tent), Some("Ruby"), None);
        // The copied line states the same facts as the caption.
        assert_eq!(
            words.scored_line,
            "Scored under Light Tent, head shadow 16\u{b0}"
        );
        assert_eq!(words.caption, "Under Light Tent, head shadow 16\u{b0}");
        assert!(!words.table_up && !words.no_light);

        let own = card_words(false, Some(tent), Some("Quartz"), Some("Quartz"));
        assert_eq!(own.caption, "Under Light Tent, head shadow 16\u{b0}");
        let other = card_words(false, Some(tent), Some("Ruby"), Some("Quartz"));
        assert_eq!(
            other.caption,
            "Under Light Tent, head shadow 16\u{b0}, shown as Ruby"
        );

        assert_eq!(
            other.scored_line,
            "Scored under Light Tent, head shadow 16\u{b0}, shown as Ruby"
        );

        let bare = card_words(false, Some(under("Light Tent", None, true)), None, None);
        assert_eq!(bare.caption, "Under Light Tent, no head shadow");
        assert!(bare.table_up);

        let dark = card_words(true, Some(tent), Some("Ruby"), Some("Quartz"));
        assert_eq!(dark.caption, "");
        assert_eq!(dark.scored_line, "");
        assert!(dark.no_light && !dark.table_up);

        let before = card_words(false, None, None, None);
        assert_eq!(before.caption, "");
        assert!(before.table_up);

        // A result without figures names no lighting, and keeps its own title.
        let failed = Scored {
            measured: false,
            ..tent
        };
        let words = card_words(false, Some(failed), Some("Ruby"), Some("Quartz"));
        assert_eq!(
            (words.caption.as_str(), words.scored_line.as_str()),
            ("", "")
        );
        assert_eq!(words.light_note, "");
        assert!(!words.no_light && !words.table_up);
    }
}
