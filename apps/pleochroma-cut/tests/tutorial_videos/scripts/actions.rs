//! Shared visible UI gestures used by the scripted tutorial routes.
mod double_click;
mod history_routes;
use crate::{
    debug_log::{self, debug_check},
    director::Film,
    held_pointer, pacing,
    support::app::pump,
    targets::{self, Query, Spot},
};
use pleochroma_cut::{
    EditorModel, ManipulateModel,
    harness_routes::operator::{HeldKey, Operator},
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// Collapses spots that expose one control twice (the same rectangle, or one inside the other,
/// such as a button and its caption) into the outer one.
fn distinct(spots: Vec<Spot>) -> Vec<Spot> {
    let keep: Vec<bool> = spots
        .iter()
        .enumerate()
        .map(|(at, spot)| {
            !spots.iter().enumerate().any(|(other_at, other)| {
                other_at != at
                    && other.rect().covers(&spot.rect())
                    && (!spot.rect().covers(&other.rect()) || other_at < at)
            })
        })
        .collect();
    spots
        .into_iter()
        .zip(keep)
        .filter_map(|(spot, kept)| kept.then_some(spot))
        .collect()
}

/// The one spot of `spots`; zero or several are errors that name `what`.
fn one_of(mut spots: Vec<Spot>, what: &str) -> Result<Spot, String> {
    match spots.len() {
        0 => Err(format!("{what} is not visible")),
        1 => Ok(spots.remove(0)),
        count => {
            let places: Vec<String> = spots
                .iter()
                .map(|spot| format!("({:.0}, {:.0})", spot.x, spot.y))
                .collect();
            Err(format!(
                "{what} is ambiguous: {count} visible controls carry it, at {}",
                places.join(", ")
            ))
        }
    }
}

impl Film<'_> {
    pub(super) fn key(&mut self, chord: &str) -> Result<(), String> {
        self.rec
            .press_keys(self.ui.window(), chord)
            .map_err(|error| format!("key {chord:?}: {error:?}"))
    }

    /// Returns the visible controls labelled `label` inside `component`.
    pub(super) fn scoped_spots(&self, component: &str, label: &str) -> Vec<Spot> {
        let view = self.view();
        let Some(root) = view
            .root
            .query_descendants()
            .match_inherits(component)
            .find_first()
        else {
            return Vec::new();
        };
        distinct(
            root.query_descendants()
                .find_all()
                .into_iter()
                .filter(|e| e.accessible_label().is_some_and(|text| text == label))
                .map(|e| Spot::of(&e))
                .filter(|spot| spot.usable(view.size))
                .collect(),
        )
    }

    /// Returns the unique control labelled `label` inside `component`.
    pub(crate) fn scoped_button(&self, component: &str, label: &str) -> Result<Spot, String> {
        one_of(
            self.scoped_spots(component, label),
            &format!("{label:?} in {component}"),
        )
    }

    pub(super) fn viewport(&self) -> Result<Spot, String> {
        targets::run(&self.view(), &Query::Id("SolidViewportView::drag_area"))
            .ok_or_else(|| "Solid viewport pointer surface is missing".into())
    }

    pub(super) fn pointer(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.uncover((x, y))?;
        self.glide_to((x, y))?;
        self.hold(Duration::from_millis(30))
    }

    /// Drags from `start` to `end` with the left button, `held` pressed meanwhile and shown
    /// as a badge.
    pub(crate) fn gesture(
        &mut self,
        start: (f32, f32),
        end: (f32, f32),
        held: Option<HeldKey>,
    ) -> Result<(), String> {
        self.uncover(start)?;
        self.uncover(end)?;
        // Making room for the end must not have put the window back over the start.
        if self.covered(start) {
            return Err("the attached window cannot leave both ends of the drag free".into());
        }
        self.glide_to(start)?;
        if let Some(key) = held {
            Operator::hold(self, None, key, true)?;
        }
        let dragged = held_pointer::held(
            self,
            |film| {
                let window = film.ui.window();
                window.dispatch_event(WindowEvent::PointerPressed {
                    position: LogicalPosition::new(start.0, start.1),
                    button: PointerEventButton::Left,
                });
                debug_log::pointer("click", window, start, (0.0, 0.0), "press, drag begins");
                pump(30);
            },
            |film| film.drag_along(None, start, end),
            |film| {
                let at = film.cursor;
                let window = film.ui.window();
                debug_log::pointer("click", window, at, (0.0, 0.0), "release, drag ends");
                window.dispatch_event(WindowEvent::PointerReleased {
                    position: LogicalPosition::new(at.0, at.1),
                    button: PointerEventButton::Left,
                });
                pump(60);
            },
        );
        if let Some(key) = held {
            Operator::hold(self, None, key, false)?;
        }
        dragged?;
        if self.ui.global::<ManipulateModel>().get_dragging() {
            return Err("pointer release left a handle drag active".into());
        }
        Ok(())
    }

    /// Clicks the unique visible control labelled `label`.
    pub(crate) fn press_label(&mut self, label: &str) -> Result<(), String> {
        let view = self.view();
        let spots = distinct(
            targets::without_guide_text(&view, view.by_label(label))
                .iter()
                .map(Spot::of)
                .filter(|spot| spot.usable(view.size))
                .collect(),
        );
        let spot = one_of(spots, &format!("control {label:?}"))?;
        self.click_and_invoke(&spot)
    }

    /// Opens the selected tier's ANGLE cell with the lesson's real double-click gesture.
    pub(super) fn open_angle_editor(&mut self, tier: &str) -> Result<Spot, String> {
        let index = self.film_select_tier(tier)?;
        let editor = self.ui.global::<EditorModel>();
        debug_check(
            "selected tier row",
            &index,
            &editor.get_selected_tier_index(),
        );
        if editor.get_selected_tier_index() != index {
            return Err(format!(
                "{tier}: row {index} selection readback failed before opening angle editor"
            ));
        }
        let row_label = format!("Tier {},", index + 1);
        let angle_cell = self.angle_cell_in_view(tier, index, &row_label)?;
        let (cx, cy) = angle_cell.center();
        let point = (cx, cy);
        self.glide_to(point)?;
        self.double_click_at(point)?;
        self.angle_input_of_row(tier, &row_label)
    }

    /// The one ANGLE cell of the selected row, checked to be on view inside the table viewport.
    fn angle_cell_in_view(
        &self,
        tier: &str,
        index: impl std::fmt::Display,
        row_label: &str,
    ) -> Result<Spot, String> {
        let view = self.view();
        let row = targets::run_label_start(&view, row_label)
            .ok_or_else(|| format!("{tier}: selected tier row is missing before double-click"))?;
        let row_element = row
            .handle
            .as_ref()
            .ok_or("selected tier row has no handle")?;
        let angle_cells = row_element
            .query_descendants()
            .match_inherits("TierAngleCell")
            .find_all();
        if angle_cells.len() != 1 {
            return Err(format!(
                "{tier}: expected one ANGLE cell in row {index}, found {}",
                angle_cells.len()
            ));
        }
        let angle_cell = Spot::of(&angle_cells[0]);
        let safe = self.safe_tier_table_viewport()?;
        let (cx, cy) = angle_cell.center();
        let visible_w =
            (angle_cell.x + angle_cell.w).min(safe.x + safe.w) - angle_cell.x.max(safe.x);
        let visible_h =
            (angle_cell.y + angle_cell.h).min(safe.y + safe.h) - angle_cell.y.max(safe.y);
        if !(cx > safe.x
            && cx < safe.x + safe.w
            && cy > safe.y
            && cy < safe.y + safe.h
            && visible_w >= angle_cell.w * 0.75
            && visible_h >= angle_cell.h * 0.6)
        {
            return Err(format!(
                "{tier}: ANGLE cell is clipped by the table viewport"
            ));
        }
        Ok(angle_cell)
    }

    /// The one usable inline angle editor the double click exposed in the row.
    fn angle_input_of_row(&self, tier: &str, row_label: &str) -> Result<Spot, String> {
        let row = targets::run_label_start(&self.view(), row_label)
            .ok_or_else(|| format!("{tier}: row disappeared after double-click"))?;
        let row = row
            .handle
            .as_ref()
            .ok_or("selected tier row has no handle")?;
        let inputs: Vec<_> = row
            .query_descendants()
            .match_inherits("TierAngleCell")
            .find_all()
            .into_iter()
            .flat_map(|cell| {
                cell.query_descendants()
                    .match_accessible_role(uiprobe::AccessibleRole::TextInput)
                    .find_all()
            })
            .map(|e| Spot::of(&e))
            .filter(|s| s.usable(self.view().size))
            .collect();
        if inputs.len() != 1 {
            return Err(format!(
                "{tier}: double-click exposed {} inline angle editors",
                inputs.len()
            ));
        }
        Ok(inputs[0].clone())
    }

    pub(super) fn inline_angle(&mut self, tier: &str, angle: &str) -> Result<(), String> {
        let input = self.open_angle_editor(tier)?;
        self.click_and_type(&input, angle)?;
        self.rec
            .press_keys(self.ui.window(), "Return")
            .map_err(|error| format!("keyboard input failed: {error:?}"))?;
        pump(80);
        // The typed value is the outcome: the row of the tier must show it.
        let Ok(wanted) = angle.trim().parse::<f64>() else {
            return Ok(());
        };
        let editor = self.ui.global::<EditorModel>();
        let shown = || {
            editor
                .get_tiers()
                .iter()
                .find(|row| row.name.trim().eq_ignore_ascii_case(tier.trim()))
                .and_then(|row| row.angle_full.trim().parse::<f64>().ok())
        };
        if !pacing::wait_real(Duration::from_secs(5), || {
            shown().is_some_and(|value| (value - wanted).abs() < 0.01)
        }) {
            return Err(format!(
                "{tier}: the typed angle {angle} did not commit (the row shows {:?})",
                shown()
            ));
        }
        Ok(())
    }

    pub(super) fn pin_solved_depth(&mut self, tier: &str) -> Result<(), String> {
        let index = self.film_select_tier(tier)?;
        let at = usize::try_from(index).map_err(|_| format!("Pin {tier:?}: no row index"))?;
        let editor = self.ui.global::<EditorModel>();
        let ready = pacing::wait_real(pacing::STEP_TIMEOUT, || {
            !editor.get_solve_running()
                && editor
                    .get_tiers()
                    .row_data(at)
                    .is_some_and(|row| !row.strategy_is_uncertain && !row.mast_full.is_empty())
        });
        if !ready {
            return Err(format!(
                "Pin {tier:?}, row {index}: current certain solved mast unavailable"
            ));
        }
        let before = editor
            .get_tiers()
            .row_data(at)
            .ok_or("Pin row disappeared")?;
        // Pin is an item of the row's "Actions for Tier N" menu: open the menu first.
        let pin = self
            .tier_row_menu_item(index, "Pin")
            .map_err(|why| format!("Pin {tier:?}, row {index}: {why}"))?;
        self.hold(pacing::RESULT_HOLD)?;
        self.click_and_invoke(&pin)?;
        let after = editor
            .get_tiers()
            .row_data(at)
            .ok_or("Pinned row disappeared")?;
        let mast = before
            .mast_full
            .parse::<f64>()
            .map_err(|_| "Pin mast is not numeric")?;
        let actual = after
            .constraint_text
            .parse::<f64>()
            .map_err(|_| "Pinned constraint is not numeric")?;
        if after.constraint_kind != 2
            || (mast - actual).abs() > 1e-8
            || before.name != after.name
            || before.angle_full != after.angle_full
            || before.indices_full != after.indices_full
        {
            return Err(format!(
                "Pin {tier:?}: did not preserve the row at solved mast {mast}, actual kind={}, value={actual}",
                after.constraint_kind
            ));
        }
        Ok(())
    }
}
