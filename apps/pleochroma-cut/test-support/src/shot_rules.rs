//! What the screenshot run judges: whether the program shows the state a shot is named after.
//! Plain functions over plain values, so that unit tests run them.

use std::{fmt::Write as _, time::Duration};

use crate::screen_rect::Rect;
use pleochroma::cast::f32_to_u32;
use pleochroma_editor::compare_view::strip::{PATTERN_RATED, PATTERN_RATING};

/// How long the RI chip may stay hidden before Load Selected is pressed.
const LOAD_AFTER: Duration = Duration::from_secs(10);

/// What the program says about the traced picture of the main window.
#[derive(Clone, Copy, Debug)]
pub struct LiveRender {
    /// A traced picture is on screen.
    pub has_picture: bool,
    /// It is a picture of the present scene.
    pub current: bool,
    /// A trace is running.
    pub running: bool,
    /// Samples done.
    pub done: i32,
    /// Samples wanted.
    pub target: i32,
}

impl LiveRender {
    /// Whether the picture is finished: of the present scene, at rest, with all its samples.
    #[must_use]
    pub const fn finished(self) -> bool {
        self.has_picture
            && self.current
            && !self.running
            && self.target > 0
            && self.done >= self.target
    }

    /// How far the render is: the samples, the stage and one number per activity.
    #[must_use]
    pub fn mark(self, stage: &str, progress: &[f32]) -> String {
        let mut mark = format!("{} of {}, {stage}", self.done, self.target);
        for share in progress {
            // Writing to a `String` cannot fail.
            let _ = write!(mark, ", {share:.2}");
        }
        mark
    }
}

const LIVE_LIMIT: Duration = Duration::from_secs(3600);
const MOVING_LIVE_LIMIT: Duration = Duration::from_secs(7200);

/// Evidence from an accepted final-quality frame, absent for preview or camera movement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcceptedTrace {
    /// Scene traced by this frame.
    pub scene: u64,
    /// Presentation counter assigned when the window accepted the picture.
    pub frame: usize,
    /// Samples represented by the frame.
    pub samples: u32,
    /// Target samples of the renderer that delivered the frame.
    pub target: u32,
    /// The renderer declared this frame converged.
    pub converged: bool,
}

/// The window and the accepted-frame receipt observed on the same event-loop turn.
#[derive(Clone, Copy, Debug)]
pub struct LiveTrace {
    /// The visible picture and its progress counters.
    pub display: LiveRender,
    /// Current scene, including changes the render thread has yet to see.
    pub scene: Option<u64>,
    /// Counter of the picture actually presented in the viewport.
    pub displayed_frame: usize,
    /// The effective compute target is local.
    pub local: bool,
    /// Most recent accepted final-quality frame, if any.
    pub accepted: Option<AcceptedTrace>,
}

impl LiveTrace {
    fn matched(self) -> Option<AcceptedTrace> {
        self.accepted.filter(|frame| {
            self.display.has_picture
                && self.display.current
                && self.scene == Some(frame.scene)
                && self.displayed_frame == frame.frame
                && frame.samples > 0
                && u32::try_from(self.display.done).ok() == Some(frame.samples)
                && u32::try_from(self.display.target).ok() == Some(frame.target)
                && frame.target > 0
        })
    }
}

/// A local screenshot trace can outlast the ordinary limit while matching samples keep rising.
pub struct LiveTraceWatch {
    patience: Duration,
    hold: Duration,
    last: Option<AcceptedTrace>,
    moved_at: Duration,
    advanced: bool,
    held_since: Option<Duration>,
}

impl LiveTraceWatch {
    /// Watch one wait for a completed local picture.
    #[must_use]
    pub const fn new(hold: Duration, patience: Duration) -> Self {
        Self {
            patience,
            hold,
            last: None,
            moved_at: Duration::ZERO,
            advanced: false,
            held_since: None,
        }
    }

    /// Check elapsed wall time and the accepted picture. True requires a stable converged frame.
    ///
    /// # Errors
    ///
    /// A time limit passed, or the accepted trace lost its identity or regressed.
    pub fn look(&mut self, now: Duration, live: LiveTrace) -> Result<bool, &'static str> {
        if self.advanced && now >= MOVING_LIVE_LIMIT {
            return Err("not finished after the 7200 s hard limit");
        }
        if !self.advanced && now >= LIVE_LIMIT {
            return Err("not finished after 3600 s without verified sample progress");
        }
        if !live.local {
            return Err("the effective compute target changed during a local trace");
        }
        let current = live.matched();
        self.check_identity(live, current)?;
        let finished = current.is_some_and(|frame| frame.converged && live.display.finished());
        // The configured stall timeout applies to work still rendering. As in the ordinary
        // wait, a genuinely finished picture has the full hold interval to prove it is stable.
        if !finished && now.saturating_sub(self.moved_at) >= self.patience {
            return Err("no verified sample progress within the configured stall timeout");
        }
        let Some(frame) = current else {
            return Ok(false);
        };
        if self.last.is_none_or(|last| frame.samples > last.samples) {
            self.moved_at = now;
            self.advanced |= self.last.is_some()
                && live.display.running
                && !frame.converged
                && frame.samples < frame.target;
        }
        if self.last != Some(frame) {
            self.held_since = None;
        }
        self.last = Some(frame);
        if !finished {
            self.held_since = None;
            return Ok(false);
        }
        let since = *self.held_since.get_or_insert(now);
        Ok(now.saturating_sub(since) >= self.hold)
    }

    fn check_identity(
        &self,
        live: LiveTrace,
        current: Option<AcceptedTrace>,
    ) -> Result<(), &'static str> {
        let Some(last) = self.last else {
            return Ok(());
        };
        if live.scene != Some(last.scene) {
            return Err("the scene changed while the local trace was settling");
        }
        if u32::try_from(live.display.target).ok() != Some(last.target)
            || live
                .accepted
                .is_some_and(|frame| frame.target != last.target)
        {
            return Err("the sample target changed while the local trace was settling");
        }
        let frame = current.ok_or("the local trace lost its accepted final-quality picture")?;
        if frame.frame < last.frame
            || frame.samples < last.samples
            || (frame.frame == last.frame && frame != last)
        {
            return Err("the accepted local trace regressed or its receipt changed");
        }
        Ok(())
    }
}

/// Refuses an empty list.
///
/// # Errors
///
/// `rows` is 0.
pub fn listed(what: &str, rows: usize) -> Result<(), String> {
    if rows == 0 {
        Err(format!("{what}: the list is empty"))
    } else {
        Ok(())
    }
}

/// Refuses an RI chip that does not show the geometric hint (state 1).
///
/// # Errors
///
/// The chip is in another state.
pub fn hint_shown(chip_state: i32) -> Result<(), String> {
    if chip_state == 1 {
        Ok(())
    } else {
        Err(format!(
            "the RI chip is in state {chip_state}, not on the hint"
        ))
    }
}

/// What must have ended before a picture of the main window is taken.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PictureNeeds {
    /// The Solid and Diagram workers are done.
    pub solid: bool,
    /// The Solid picture fills its view.
    pub sized: bool,
    /// The traced picture is finished.
    pub traced: bool,
}

/// What must have ended before a picture of the main window is taken. View modes: 0 Solid,
/// 1 Path-Traced, 2 Solid + Path-Traced, 3 Diagram, 4 Ray-Traced, 5 Solid + Ray-Traced.
#[must_use]
pub const fn picture_needs(cutting: bool, shown: bool, mode: i32) -> PictureNeeds {
    let (solid, sized, traced) = if cutting {
        (true, true, false)
    } else if shown {
        match mode {
            0 => (true, true, false),
            1 | 4 => (false, false, true),
            2 | 5 => (true, true, true),
            3 => (true, false, false),
            _ => (false, false, false),
        }
    } else {
        (false, false, false)
    };
    PictureNeeds {
        solid,
        sized,
        traced,
    }
}

/// Whether a picture of `drawn` pixels fills a view of `view` logical pixels; 1 pixel of slack
/// on each side.
#[must_use]
pub fn drawn_at_size(view: [f32; 2], scale: f32, drawn: [u32; 2]) -> bool {
    let wanted = view.map(|extent| f32_to_u32((extent * scale).round()));
    wanted[0].abs_diff(drawn[0]) <= 1 && wanted[1].abs_diff(drawn[1]) <= 1
}

/// Whether the Color Pattern window has drawn: idle, with both pictures there.
#[must_use]
pub const fn pattern_drawn(render_state: i32, widths: [u32; 2]) -> bool {
    render_state == 0 && widths[0] > 0 && widths[1] > 0
}

/// Whether exactly the expected trials have their leading Brilliance, Windowing and Extinction.
/// A row carries its metrics-ready flag and the three displayed figure values.
#[must_use]
pub fn trials_measured(expected: usize, rows: &[(bool, Vec<String>)]) -> (bool, String) {
    let finished = rows
        .iter()
        .filter(|(ready, cells)| {
            *ready && cells.len() == 3
                && cells.iter().all(|text| {
                    text.trim().parse::<f32>().is_ok_and(|value| (0.0..=100.0).contains(&value))
                })
        })
        .count();
    (
        expected > 0 && rows.len() == expected && finished == expected,
        format!("{finished} measured, {} shown, {expected} expected", rows.len()),
    )
}

/// What the program says about an open comparison.
#[derive(Clone, Debug)]
pub struct Comparison {
    /// Why its pictures are not those of the present view; `None` when they are.
    pub unsettled: Option<String>,
    /// The tilt average is running.
    pub tilt_running: bool,
    /// The tilt average is there.
    pub tilt_done: bool,
    /// The tilt average's share, 0 to 1.
    pub tilt_progress: f32,
    /// `CompareModel.pattern_state`.
    pub pattern_state: i32,
}

impl Comparison {
    /// Whether nothing is being worked on any more.
    #[must_use]
    pub const fn finished(&self) -> bool {
        self.unsettled.is_none() && !self.tilt_running && self.pattern_state != PATTERN_RATING
    }

    /// How far the comparison is.
    #[must_use]
    pub fn mark(&self) -> String {
        format!(
            "{}, tilt {:.0} %, pattern {}",
            self.unsettled.as_deref().unwrap_or("settled"),
            self.tilt_progress * 100.0,
            self.pattern_state
        )
    }

    /// Refuses a comparison without its tilt average or its pattern rating; `note` is what the
    /// app says about its figures.
    ///
    /// # Errors
    ///
    /// The comparison was not measured.
    pub fn measured(&self, note: &str) -> Result<(), String> {
        if self.tilt_done && self.pattern_state == PATTERN_RATED {
            Ok(())
        } else {
            Err(format!("the comparison was not measured: {note}"))
        }
    }
}

/// Refuses a picture of the Optimize tab that does not show the best candidate picked and whole.
///
/// `selected` is the picked candidate (0 is the best), `row` the card of candidate 1 and `crop`
/// the part of the window the picture keeps.
///
/// # Errors
///
/// Another candidate is picked, the list is not on screen, or the card is cut off.
pub fn best_candidate_shown(selected: i32, row: Option<Rect>, crop: Rect) -> Result<(), String> {
    if selected != 0 {
        return Err(format!("candidate {selected} is picked, not the best one"));
    }
    let row = row.ok_or_else(|| "the list of candidates is not on screen".to_owned())?;
    if crop.holds(row) {
        Ok(())
    } else {
        Err("candidate 1 is cut off".to_owned())
    }
}

pub mod baseline_tilt;

/// The sentence for a caption of the tilt averages that names another range than `range`.
fn caption_range(text: &str, range: &str) -> Result<(), String> {
    let wanted = format!("Tilt average {range}");
    if text == wanted {
        Ok(())
    } else {
        Err(format!("the caption reads \"{text}\", not \"{wanted}\""))
    }
}

/// Refuses a comparison whose tilt rows are not in the picture.
///
/// `range` is the tilt range on display, `caption` the caption above the rows with its place,
/// `rows` the list rows below it and `areas` the visible parts of the two scroll areas.
///
/// # Errors
///
/// There is no caption, it names another range, or the caption or one of the three tilt rows is
/// not whole in both areas.
pub fn tilt_rows_shown(
    range: &str,
    caption: Option<(&str, Rect)>,
    rows: &[Rect],
    areas: [Rect; 2],
) -> Result<(), String> {
    let (text, place) = caption.ok_or_else(|| "the comparison shows no tilt average".to_owned())?;
    caption_range(text, range)?;
    let whole = |part: &Rect| areas.iter().all(|area| area.holds(*part));
    if rows.len() >= 3 && whole(&place) && rows.iter().take(3).all(whole) {
        Ok(())
    } else {
        Err("the comparison does not show its tilt rows".to_owned())
    }
}

/// Refuses a figures card that is folded, of another tilt range or not whole in the picture.
///
/// `range` is the tilt range on display, `caption` the card's tilt caption with its place, `card`
/// the card and `view` the 3D view it lies on.
///
/// # Errors
///
/// There is no caption, it names another range, or the card does not hold the caption or the view
/// not the card.
pub fn card_shown(
    range: &str,
    caption: Option<(&str, Rect)>,
    card: Rect,
    view: Rect,
) -> Result<(), String> {
    let (text, place) = caption.ok_or_else(|| "the figures card is folded".to_owned())?;
    caption_range(text, range)?;
    if card.holds(place) && view.holds(card) {
        Ok(())
    } else {
        Err("the figures card does not fit into the picture".to_owned())
    }
}

/// The crop of a section of a dialog: from 12 px above its heading, but not above `area`, to 8 px
/// above the `next` heading, or to the bottom of `area`; left and right are those of `card`.
#[must_use]
pub fn section_crop(area: Rect, card: Rect, heading: Rect, next: Option<Rect>) -> Rect {
    let top = (heading.y - 12.0).max(area.y);
    let bottom = next.map_or_else(|| area.bottom(), |next| (next.y - 8.0).min(area.bottom()));
    Rect {
        x: card.x,
        y: top,
        w: card.w,
        h: bottom - top,
    }
}

/// Refuses a picture that does not hold `row` whole.
///
/// # Errors
///
/// `{what} is not in the picture`.
pub fn holds_row(what: &str, crop: Rect, row: Option<Rect>) -> Result<(), String> {
    if row.is_some_and(|row| crop.holds(row)) {
        Ok(())
    } else {
        Err(format!("{what} is not in the picture"))
    }
}

/// Refuses a picture of the Optimize tab that does not show it as it opens.
///
/// `aims` is the picked aim before the shot and now, `tiles` the group box "Optimize
/// Objective", `button` the control "Optimize" and `dock` the visible part of the dock.
///
/// # Errors
///
/// The aim changed, or the tiles or the button are missing or cut off.
pub fn optimize_tab_shown(
    aims: [i32; 2],
    tiles: Option<Rect>,
    button: Option<Rect>,
    dock: Rect,
) -> Result<(), String> {
    let [before, now] = aims;
    if before != now {
        return Err(format!("the shot changed the aim from {before} to {now}"));
    }
    let whole = |part: Option<Rect>| part.is_some_and(|part| dock.holds(part));
    if !whole(tiles) {
        return Err("the tiles under AIM FOR are not whole in the picture".to_owned());
    }
    if !whole(button) {
        return Err("the Optimize button is not in the picture".to_owned());
    }
    Ok(())
}

/// Refuses a Render tab that does not show the quality a new user sees: the tile Balanced (1),
/// 256 samples and the resolution of the launch.
///
/// `resolutions` is the resolution index after the launch and now.
///
/// # Errors
///
/// The tile, the sample count or the resolution is another.
pub fn default_quality_shown(
    preset: i32,
    samples: i32,
    resolutions: [i32; 2],
) -> Result<(), String> {
    let [launched, now] = resolutions;
    if preset == 1 && samples == 256 && launched == now {
        Ok(())
    } else {
        Err(format!(
            "the Render tab does not show the default quality (tile {preset}, {samples} samples)"
        ))
    }
}

/// Refuses a Paths window without cards or without a laid out grid.
///
/// # Errors
///
/// There is no card, or there is less than one column.
pub fn gallery_shown(cards: usize, columns: i32) -> Result<(), String> {
    if cards == 0 {
        Err("the Paths window lists no path".to_owned())
    } else if columns < 1 {
        Err("the Paths window has not laid out its cards".to_owned())
    } else {
        Ok(())
    }
}

/// Refuses a picture of Load Job View that does not show the job's view under its banner.
///
/// `view_owner` is `ViewportModel.view_owner` (3 is a render job) and `banner` says whether the
/// component `JobViewBanner` is on screen.
///
/// # Errors
///
/// The picture belongs to another owner than the job, or the banner is not on screen.
pub fn job_view_shown(view_owner: i32, banner: bool) -> Result<(), String> {
    if view_owner != 3 {
        Err(format!(
            "the picture belongs to owner {view_owner}, not to the job"
        ))
    } else if banner {
        Ok(())
    } else {
        Err("the job's banner is not on screen".to_owned())
    }
}

/// Whether every layout of the plan has its small picture.
///
/// A picture that failed is no longer waited for, so it has to be told.
///
/// # Errors
///
/// How many are missing.
pub fn layout_pictures(has: &[bool]) -> Result<(), String> {
    match has.iter().filter(|&&picture| !picture).count() {
        0 => Ok(()),
        1 => Err("1 picture of the layouts is missing".to_owned()),
        missing => Err(format!("{missing} pictures of the layouts are missing")),
    }
}

/// Whether the design is solved and at rest.
///
/// `state` is the solve state of the editor in lower case.
#[must_use]
pub fn solved(running: bool, state: &str) -> bool {
    !running && state == "solved"
}

/// The layer of the first weakness row that has one.
///
/// `layers` holds the layer code of every row; 0 is no layer.
///
/// # Errors
///
/// No row has a layer.
pub fn first_layer(layers: &[i32]) -> Result<i32, String> {
    layers
        .iter()
        .copied()
        .find(|&layer| layer != 0)
        .ok_or_else(|| "the look found no weakness with a layer".to_owned())
}

/// Whether the rock layers are drawn over the traced picture.
///
/// `width` is that of the layer picture and `note` what the app says about the layers.
///
/// # Errors
///
/// The app says why it cannot draw them.
pub fn layer_drawn(sensed: bool, ready: bool, width: u32, note: &str) -> Result<bool, String> {
    if note.is_empty() {
        Ok(sensed && ready && width > 0)
    } else {
        Err(format!("the layers are not drawn: {note}"))
    }
}

/// The edit warning's component and its mounted buttons.
#[derive(Clone, Copy, Debug)]
pub struct LiveLayerWarning<'a> {
    /// The visible bounds of the scrollable banner slot.
    pub slot: Rect,
    /// The bounds of the banner, including the message.
    pub bounds: Rect,
    /// The accessible names and window-coordinate bounds of its buttons.
    pub actions: &'a [(String, Rect)],
}

/// The measured overlay bounds in the screenshot's window coordinates.
#[derive(Clone, Copy, Debug)]
pub struct LiveLayerGeometry<'a> {
    /// The whole screenshot window.
    pub window: Rect,
    /// The editor's `SolidViewportView`.
    pub viewport: Rect,
    /// The Optical Diagnostics panel.
    pub diagnostics: Option<Rect>,
    /// The render status pill.
    pub status: Option<Rect>,
    /// The editor warning if the app mounted it.
    pub warning: Option<LiveLayerWarning<'a>>,
    /// The editor figures card if the app mounted it.
    pub figures: Option<Rect>,
}

impl LiveLayerGeometry<'_> {
    /// Checks that the live view's required components fit and its overlays leave one another
    /// visible. The figures may be absent only when a real warning leaves no room.
    ///
    /// # Errors
    ///
    /// A needed component is missing, its rectangle is clipped or invalid, or the overlays collide.
    pub fn check(self, warning_required: bool) -> Result<(), String> {
        if !valid_shot_rect(self.window) {
            return Err(format!(
                "invalid screenshot window bounds {:?}",
                self.window
            ));
        }
        live_bounds(self.window, "SolidViewportView", Some(self.viewport))?;
        let diagnostics = live_bounds(self.viewport, "OpticalPanel", self.diagnostics)?;
        let status = live_bounds(self.viewport, "StatusPill", self.status)?;
        reject_overlap("OpticalPanel", diagnostics, "StatusPill", status)?;
        match (warning_required, self.warning) {
            (true, Some(warning)) => {
                warning.check(self.viewport, status)?;
                reject_overlap(
                    "OpticalPanel",
                    diagnostics,
                    "EditProblemBanner",
                    warning.bounds,
                )?;
            }
            (true, None) => {
                return Err(
                    "the current design needs an EditProblemBanner, but it is missing".into(),
                );
            }
            (false, Some(_)) => {
                return Err(
                    "an EditProblemBanner is shown without a current problem to report".into(),
                );
            }
            (false, None) => {}
        }

        // The folded card needs 36 px, plus 8 below the banner slot and 4 above the status row.
        let figures_fit = self
            .warning
            .is_none_or(|warning| warning.slot.bottom() + 8.0 + 36.0 + 4.0 <= status.y);
        if self.figures.is_some() || figures_fit {
            let figures = live_bounds(self.viewport, "EditFigures", self.figures)?;
            reject_overlap("StatusPill", status, "EditFigures", figures)?;
            reject_overlap("OpticalPanel", diagnostics, "EditFigures", figures)?;
            if let Some(warning) = self.warning {
                reject_overlap("EditProblemBanner", warning.bounds, "EditFigures", figures)?;
            }
        }
        Ok(())
    }
}

impl LiveLayerWarning<'_> {
    fn check(self, viewport: Rect, status: Rect) -> Result<(), String> {
        live_bounds(viewport, "DesignBanners", Some(self.slot))?;
        live_bounds(self.slot, "EditProblemBanner", Some(self.bounds))?;
        for name in ["Undo Last Change", "Hide This Message"] {
            if !self.actions.iter().any(|(label, _)| label == name) {
                return Err(format!("EditProblemBanner is missing {name}"));
            }
        }
        for (name, bounds) in self.actions {
            live_bounds(self.bounds, name, Some(*bounds))?;
            reject_overlap("StatusPill", status, name, *bounds)?;
        }
        for (index, (name, bounds)) in self.actions.iter().enumerate() {
            for (other_name, other_bounds) in &self.actions[index + 1..] {
                reject_overlap(name, *bounds, other_name, *other_bounds)?;
            }
        }
        reject_overlap("StatusPill", status, "EditProblemBanner", self.bounds)
    }
}

fn valid_shot_rect(rect: Rect) -> bool {
    [rect.x, rect.y, rect.w, rect.h, rect.right(), rect.bottom()]
        .into_iter()
        .all(f32::is_finite)
        && rect.w > 0.0
        && rect.h > 0.0
}

fn live_bounds(outer: Rect, name: &str, bounds: Option<Rect>) -> Result<Rect, String> {
    let bounds = bounds.ok_or_else(|| format!("{name} is missing from the live-layer shot"))?;
    if !valid_shot_rect(bounds) {
        return Err(format!("{name} has invalid bounds {bounds:?}"));
    }
    if bounds.x < outer.x
        || bounds.y < outer.y
        || bounds.right() > outer.right()
        || bounds.bottom() > outer.bottom()
    {
        return Err(format!("{name} {bounds:?} is clipped by {outer:?}"));
    }
    Ok(bounds)
}

fn reject_overlap(name: &str, bounds: Rect, other_name: &str, other: Rect) -> Result<(), String> {
    if bounds.overlaps(other) {
        return Err(format!("{name} {bounds:?} overlaps {other_name} {other:?}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// The changes that make the tiers of one side steeper or flatter by one tangent ratio.
///
/// `tiers` holds the name and the size of the angle of every tier, in degrees. The answer holds
/// the position and the change in degrees of every tier whose name starts with `side` and whose
/// angle can change.
///
/// # Errors
///
/// No tier of that side has an angle to change.
pub fn side_nudges(
    tiers: &[(String, f32)],
    side: char,
    factor: f32,
) -> Result<Vec<(i32, f32)>, String> {
    let nudges: Vec<(i32, f32)> = tiers
        .iter()
        .enumerate()
        .filter(|(_, (name, angle))| name.starts_with(side) && *angle > 0.005 && *angle < 89.995)
        .filter_map(|(position, (_, angle))| {
            let tilted = (factor * angle.to_radians().tan()).atan().to_degrees();
            i32::try_from(position)
                .ok()
                .map(|position| (position, tilted - angle))
        })
        .collect();
    if nudges.is_empty() {
        Err(format!(
            "the design has no {side} tier with an angle to change"
        ))
    } else {
        Ok(nudges)
    }
}

/// Whether the variant called `name` is listed with its picture.
///
/// A row is `(name, has a picture)`.
#[must_use]
pub fn variant_ready(rows: &[(String, bool)], name: &str) -> bool {
    rows.iter()
        .any(|(row, has_picture)| *row == name && *has_picture)
}

/// Refuses two variants whose pictures cannot tell them apart.
///
/// # Errors
///
/// A picture is missing or empty, or both are equal.
pub fn pictures_differ(first: Option<&[u8]>, second: Option<&[u8]>) -> Result<(), String> {
    match (first, second) {
        (Some(first), Some(second)) if !first.is_empty() && !second.is_empty() => {
            if first == second {
                Err("the two variants look the same".to_owned())
            } else {
                Ok(())
            }
        }
        _ => Err("a variant has no picture".to_owned()),
    }
}

/// Whether Load Selected is to be pressed: not pressed yet, no design, and the wait is long.
#[must_use]
pub fn load_by_hand(asked: bool, has_design: bool, waited: Duration) -> bool {
    !asked && !has_design && waited > LOAD_AFTER
}
