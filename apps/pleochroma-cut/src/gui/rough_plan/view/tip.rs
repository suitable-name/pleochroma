//! The hover tooltip of the view: what it says for what is under the pointer, and showing it.
//!
//! The window's tooltip texts are rewritten only when the tip differs from the one they show.
//! The comparison is over the whole tip (title, lines, color and the stone's axis line), not
//! the title alone: two stones of different results can share a title and differ in weight,
//! size and place.

use super::{ViewState, interaction::Picked, scan::OUTLINE_COLOUR, scene::SceneKind};
use crate::{
    RoughPlanModel,
    gui::rough_plan::{host::Host, metrics::PALETTE},
};
use pleochroma_cut_core::rough_plan::RoughLayout;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::fmt::Write as _;

/// What the hover tooltip of the view says.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tip {
    /// The bold first line.
    title: String,
    /// The lines under it.
    lines: Vec<String>,
    /// The dot's color: the design's in a result, the accent otherwise.
    color: [u8; 3],
    /// The stone the tip is about, whose axis line is read from the window's stone rows.
    stone: Option<usize>,
}

/// "Click to cut the edge Top-Right" for the hint "Click to cut edge Top-Right".
#[must_use]
fn box_tip_title(hint: &str) -> String {
    hint.replacen("cut edge ", "cut the edge ", 1)
        .replacen("cut corner ", "cut the corner ", 1)
}

/// The tooltip for what is under the pointer: a stone of the result shown (its design, weight,
/// size and place in the cut plan), or the hint of an edge, a corner, a face or a cut.
#[must_use]
pub(super) fn tip_for(
    view: &ViewState,
    layouts: &[RoughLayout],
    picked: Picked,
    hint: &str,
) -> Option<Tip> {
    let accent = OUTLINE_COLOUR;
    match picked {
        Picked::Nothing | Picked::Surface => None,
        Picked::Stone(stone) => {
            let SceneKind::Fit(fit) = &view.scene.as_deref()?.kind else {
                return None;
            };
            let info = fit.info.get(stone)?;
            let mut lines = Vec::new();
            let size = view
                .fit_result
                .and_then(|result| layouts.get(result))
                .and_then(|layout| layout.stones.get(stone))
                .map(|placed| placed.stone_size_mm);
            lines.push(size.map_or_else(
                || format!("{:.2} ct", info.carat),
                |s| {
                    format!(
                        "{:.2} ct \u{b7} {:.1} \u{d7} {:.1} \u{d7} {:.1} mm",
                        info.carat, s[0], s[1], s[2]
                    )
                },
            ));
            if let Some(position) = info.position {
                lines.push(format!(
                    "slab {}, bar {}, piece {}",
                    position.slab, position.bar, position.piece
                ));
            }
            if !info.note.is_empty() {
                lines.push(info.note.clone());
            }
            let group = fit.stone_group.get(stone).copied().unwrap_or(0);
            Some(Tip {
                title: format!("Stone {} \u{b7} {}", stone + 1, info.title),
                lines,
                color: PALETTE[group % PALETTE.len()],
                stone: Some(stone),
            })
        }
        Picked::Box(_) => (!hint.is_empty()).then(|| Tip {
            title: box_tip_title(hint),
            lines: Vec::new(),
            color: accent,
            stone: None,
        }),
        Picked::Facet(_) | Picked::Cut(_) => (!hint.is_empty()).then(|| Tip {
            title: hint.to_string(),
            lines: Vec::new(),
            color: accent,
            stone: None,
        }),
    }
}

/// Whether the window's tooltip texts must be written for `tip`: it is not the tip they show
/// (`shown`, the whole tip as last written) or the tooltip is hidden. Remembers `tip` as shown.
fn needs_rewrite(shown: &mut Option<Tip>, tip: &Tip, visible: bool) -> bool {
    let same = shown.as_ref() == Some(tip);
    if !same {
        *shown = Some(tip.clone());
    }
    !same || !visible
}

/// Shows `tip` beside the pointer at `at` (view coordinates), or hides the tooltip. A stone's tip
/// gets the axis line of its row in the result card ("Axis 12° from the table normal · 15° off").
pub(super) fn show_tip(host: &Host, tip: Option<&Tip>, at: (f32, f32)) {
    let model = host.window.global::<RoughPlanModel>();
    let Some(tip) = tip else {
        host.session.borrow_mut().view.shown_tip = None;
        if model.get_hover_tip_visible() {
            model.set_hover_tip_visible(false);
        }
        return;
    };
    let mut tip = tip.clone();
    if let Some(stone) = tip.stone
        && let Some(row) = model
            .get_stone_rows()
            .iter()
            .find(|row| usize::try_from(row.stone).is_ok_and(|s| s == stone))
    {
        let mut axis = row.angle_text.to_string();
        if !row.status.is_empty() {
            let _ = write!(axis, " \u{b7} {}", row.status);
        }
        if !axis.is_empty() {
            tip.lines.push(axis);
        }
    }
    let rewrite = needs_rewrite(
        &mut host.session.borrow_mut().view.shown_tip,
        &tip,
        model.get_hover_tip_visible(),
    );
    if rewrite {
        let rows: Vec<SharedString> = tip.lines.iter().map(SharedString::from).collect();
        model.set_hover_tip_title(tip.title.clone().into());
        model.set_hover_tip_lines(ModelRc::new(VecModel::from(rows)));
        model.set_hover_tip_color(slint::Color::from_rgb_u8(
            tip.color[0],
            tip.color[1],
            tip.color[2],
        ));
    }
    model.set_hover_tip_x(at.0);
    model.set_hover_tip_y(at.1);
    model.set_hover_tip_visible(true);
}

#[cfg(test)]
mod tests {
    use super::{super::test_planner::planner, *};
    use crate::{RoughStoneRow, gui::rough_plan::host::close_planner_window};
    use pleochroma_cut_ui_units::on_ui_thread;

    fn tip(title: &str, line: &str) -> Tip {
        Tip {
            title: title.to_string(),
            lines: vec![line.to_string()],
            color: OUTLINE_COLOUR,
            stone: Some(0),
        }
    }

    #[test]
    fn a_box_hint_becomes_the_tooltip_sentence() {
        assert_eq!(
            box_tip_title("Click to cut edge Top-Right"),
            "Click to cut the edge Top-Right"
        );
        assert_eq!(
            box_tip_title("Click to cut corner Top-Front-Left"),
            "Click to cut the corner Top-Front-Left"
        );
    }

    #[test]
    fn rust_sends_the_place_of_the_pointer() {
        on_ui_thread(|| {
            let (_main, host) = planner();
            let model = host.window.global::<RoughPlanModel>();
            let first = tip("Stone 1", "0.62 ct");
            let place = || (model.get_hover_tip_x(), model.get_hover_tip_y());

            show_tip(&host, Some(&first), (100.0, 50.0));
            assert_eq!(place(), (100.0, 50.0));
            assert!(model.get_hover_tip_visible());
            show_tip(&host, Some(&first), (120.0, 60.0));
            assert_eq!(place(), (120.0, 60.0));
            show_tip(&host, None, (0.0, 0.0));
            assert!(!model.get_hover_tip_visible());
            assert!(host.session.borrow().view.shown_tip.is_none());

            host.stone_rows.set_vec(vec![RoughStoneRow {
                stone: 0,
                angle_text: "Axis 12\u{b0} from the table normal".into(),
                status: "15\u{b0} off".into(),
                ..RoughStoneRow::default()
            }]);
            show_tip(&host, Some(&first), (100.0, 50.0));
            assert_eq!(
                model.get_hover_tip_lines().row_data(1).as_deref(),
                Some("Axis 12\u{b0} from the table normal \u{b7} 15\u{b0} off")
            );
            close_planner_window();
        });
    }

    /// Two stones can share a title: a tip with the same title and other lines is written again.
    #[test]
    fn a_tip_with_the_same_title_and_other_lines_is_written_again() {
        let mut shown = None;
        let first = tip("Stone 1 \u{b7} Barion", "0.62 ct");
        assert!(
            needs_rewrite(&mut shown, &first, false),
            "nothing shown yet"
        );
        assert!(
            !needs_rewrite(&mut shown, &first, true),
            "the same tip stays"
        );
        let other = tip("Stone 1 \u{b7} Barion", "0.95 ct");
        assert!(
            needs_rewrite(&mut shown, &other, true),
            "same title, other lines"
        );
        assert_eq!(shown, Some(other.clone()));
        let recolored = Tip {
            color: [1, 2, 3],
            ..other.clone()
        };
        assert!(
            needs_rewrite(&mut shown, &recolored, true),
            "same title, other color"
        );
        assert!(
            needs_rewrite(&mut shown, &recolored, false),
            "hidden tooltip is written"
        );
    }
}
