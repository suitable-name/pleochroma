//! Readiness and live geometry of the Baseline tilt card.

use crate::{
    frame::{Pane, ScreenRect, find_inherits, rect_of},
    support::{ElementHandle, WindowView},
};
use pleochroma_cut::{
    BaselineModel, MainWindow, TiltWindows, gui::harness_baseline_at_rest, harness_support,
};
use pleochroma_cut_test_support::{screen_rect::Rect, shot_rules::baseline_tilt};
use slint::{ComponentHandle, Model};

pub(super) fn baseline_scored(ui: &MainWindow, range: &str) -> bool {
    let model = ui.global::<BaselineModel>();
    ui.global::<TiltWindows>().get_displayed() == range
        && model.get_card_compared()
        && !model.get_stale()
        && !model.get_measuring_tilt()
        && harness_baseline_at_rest()
}

pub(super) fn baseline_state(ui: &MainWindow) -> String {
    let model = ui.global::<BaselineModel>();
    let rows: Vec<_> = model
        .get_card_open()
        .iter()
        .filter(|row| row.name.starts_with("Tilt "))
        .map(|row| (row.name, row.value))
        .collect();
    format!(
        "range {:?}, compared {}, stale {}, measuring {}, at rest {}, tilt {}, note {:?}, rows {rows:?}",
        ui.global::<TiltWindows>().get_displayed(),
        model.get_card_compared(),
        model.get_stale(),
        model.get_measuring_tilt(),
        harness_baseline_at_rest(),
        model.get_card_has_tilt(),
        model.get_note()
    )
}

pub(super) fn measured_baseline_labels(ui: &MainWindow, range: &str) -> Result<[String; 3], String> {
    let model = ui.global::<BaselineModel>();
    if !baseline_scored(ui, range) || !model.get_card_has_tilt() {
        return Err(format!(
            "the Baseline has no current measured tilt data for {range:?}: {}",
            baseline_state(ui)
        ));
    }
    let open = model.get_card_open();
    let tilt: Vec<_> = open.iter().filter(|row| row.name.starts_with("Tilt ")).collect();
    let rows: Vec<_> = tilt.iter().map(|row| (row.name.as_str(), row.value.as_str())).collect();
    baseline_tilt::measured_labels(&rows)
}

#[derive(PartialEq)]
pub(super) struct TiltGroup {
    pub(super) caption: (String, Rect),
    rows: Vec<(String, Rect)>,
}

pub(super) struct BaselineTiltCard<'a> {
    figures: ElementHandle,
    pane: Pane<'a, MainWindow>,
    pub(super) card: Rect,
    pub(super) picture: Rect,
    clip: Rect,
}

impl<'a> BaselineTiltCard<'a> {
    pub(super) fn read(ui: &'a MainWindow) -> Result<Self, String> {
        let view = WindowView::of("MainWindow", ui);
        let edit = find_inherits(&view, "EditFigures")
            .ok_or_else(|| "the EditFigures card is missing".to_owned())?;
        // The Baseline card precedes the optional Crystal Axis card.
        let figures = edit.query_descendants().match_inherits("PleoFigures").find_first()
            .ok_or_else(|| "the Baseline figures card is missing".to_owned())?;
        let controls = figures.query_descendants().find_all();
        let has = |label| controls.iter().any(|e| e.accessible_label().as_deref() == Some(label));
        match (has("Fold Figures"), has("Show Figures")) {
            (true, false) => {}
            (false, true) => return Err("the Baseline figures card is folded".to_owned()),
            _ => return Err("the Baseline figures card has inconsistent fold controls".to_owned()),
        }
        let pane = Pane::by_id_below(ui, "MainWindow", &figures, "PleoFigures::body")?;
        let card = Rect::of(&edit);
        let picture = rect_of(&view, "SolidViewportView")?;
        let clip = pane.rect().common(card).and_then(|clip| clip.common(picture))
            .ok_or_else(|| "the open Baseline figures body is completely clipped".to_owned())?;
        Ok(Self { figures, pane, card, picture, clip })
    }

    fn labels(&self, owner: &str, prefix: &str) -> Vec<(String, Rect)> {
        self.figures.query_descendants().match_inherits(owner).find_all().into_iter()
            .filter_map(|element| {
                let label = element.accessible_label()?;
                label.starts_with(prefix).then(|| (label.to_string(), Rect::of(&element)))
            })
            .collect()
    }

    pub(super) fn group(&self, prefix: &str, range: &str, expected: &[String; 3]) -> Result<TiltGroup, String> {
        let titles = self.labels("Text", prefix);
        let caption = match titles.as_slice() {
            [] => None,
            [caption] => Some((caption.0.as_str(), caption.1)),
            _ => return Err(format!("the Baseline shows multiple tilt captions: {titles:?}")),
        };
        let mut rows = self.labels("FigureRow", "Tilt ");
        rows.sort_by(|(_, a), (_, b)| a.y.total_cmp(&b.y));
        baseline_tilt::group_shown(range, caption, &rows, expected, self.clip)?;
        let caption = titles.into_iter().next()
            .ok_or_else(|| "the validated Baseline tilt caption disappeared".to_owned())?;
        Ok(TiltGroup { caption, rows })
    }

    fn named_rect(&self, id: &str) -> Result<Rect, String> {
        self.figures.query_descendants().match_id(id).find_first()
            .map(|element| Rect::of(&element))
            .filter(|rect| {
                rect.h > 0.0 && rect.w > 0.0 && rect.right().is_finite() && rect.bottom().is_finite()
            })
            .ok_or_else(|| format!("{id} has no measurable bounds"))
    }

    fn contents(&self) -> String {
        let visible: Vec<_> = self.pane.contents().iter().filter_map(|element| {
            let label = element.accessible_label()?;
            let bounds = Rect::of(element);
            (label.starts_with("Tilt ") || bounds.common(self.clip).is_some()).then(|| {
                (element.type_name(), element.accessible_role(), label, bounds)
            })
        }).take(24).collect();
        format!("clip {:?}, body labels (type, role, label, bounds) {visible:?}", self.clip)
    }

    fn wheel_step(&self, direction: f32) -> Result<Option<f32>, String> {
        let body = self.named_rect("PleoFigures::body")?;
        let column = self.named_rect("PleoFigures::column")?;
        if column.h <= body.h {
            return Ok(None);
        }
        let remaining = if direction > 0.0 { column.bottom() - body.bottom() } else { body.y - column.y };
        // At an end stop the wheel can reach the stone. Leave the last subpixel to layout.
        Ok((remaining > 1.0).then(|| direction * remaining.min((self.clip.h * 0.2).min(32.0))))
    }
}

pub(super) fn reveal_baseline_tilt(
    ui: &MainWindow,
    prefix: &str,
    range: &str,
    expected: &[String; 3],
) -> Result<(), String> {
    const TURNS_PER_DIRECTION: usize = 32;
    let camera = BaselineCamera::read();
    let mut first = None;
    for direction in [1.0, -1.0] {
        for _ in 0..TURNS_PER_DIRECTION {
            let card = BaselineTiltCard::read(ui)?;
            match card.group(prefix, range, expected) {
                Ok(_) => return Ok(()),
                Err(why) => {
                    first.get_or_insert_with(|| format!("{why}; {}", card.contents()));
                }
            }
            let step = card.wheel_step(direction).map_err(|why| {
                format!(
                    "cannot scroll the Baseline: {why}; first mismatch: {first:?}; {}; {}",
                    card.contents(),
                    baseline_state(ui)
                )
            })?;
            let Some(step) = step else { break };
            card.pane.wheel_in(step, card.clip);
            let current = BaselineCamera::read();
            if !camera.unchanged(&current) {
                return Err(format!(
                    "wheel moved the Baseline camera from ({}) to ({}); expected readings {expected:?}; first mismatch: {first:?}; {}",
                    camera.describe(),
                    current.describe(),
                    baseline_state(ui)
                ));
            }
        }
    }
    let card = BaselineTiltCard::read(ui)?;
    card.group(prefix, range, expected).map(|_| ()).map_err(|why| {
        format!(
            "first Baseline tilt mismatch: {first:?}; last: {why}; {}; {}",
            card.contents(),
            baseline_state(ui)
        )
    })
}

struct BaselineCamera {
    pose: [f32; 3],
    pan: [f32; 2],
    shift: f32,
}

impl BaselineCamera {
    fn read() -> Self {
        Self {
            pose: harness_support::camera_pose().into(),
            pan: harness_support::camera_pan(),
            shift: harness_support::camera_frame_shift(),
        }
    }

    fn direction_and_pan(&self) -> [u32; 4] {
        [self.pose[0], self.pose[1], self.pan[0], self.pan[1]].map(f32::to_bits)
    }

    fn unchanged(&self, current: &Self) -> bool {
        self.direction_and_pan() == current.direction_and_pan()
            && self.pose[2].to_bits() == current.pose[2].to_bits()
            && self.shift.to_bits() == current.shift.to_bits()
    }

    fn describe(&self) -> String {
        let [yaw, pitch, distance] = self.pose;
        let [x, y] = self.pan;
        format!(
            "yaw {yaw:?}, pitch {pitch:?}, distance {distance:?}, pan {:?}, shift {:?}, effective pan {:?}",
            self.pan,
            self.shift,
            [x, y - self.shift]
        )
    }
}

pub(super) struct BaselineReading {
    camera: BaselineCamera,
    pub(super) labels: [String; 3],
}

impl BaselineReading {
    pub(super) fn read(ui: &MainWindow, range: &str, phase: &str) -> Result<Self, String> {
        let camera = BaselineCamera::read();
        let labels = measured_baseline_labels(ui, range)
            .map_err(|why| format!("{phase}: {why}; camera {}", camera.describe()))?;
        Ok(Self { camera, labels })
    }

    pub(super) fn check_unfolded(&self, open: &Self) -> Result<(), String> {
        // Unfolding changes the free picture band and can re-fit distance and vertical shift.
        if self.camera.direction_and_pan() != open.camera.direction_and_pan() || self.labels != open.labels {
            return Err(self.mismatch(open, "unfolding the Baseline"));
        }
        Ok(())
    }

    pub(super) fn check(&self, ui: &MainWindow, range: &str, phase: &str) -> Result<(), String> {
        let current = Self::read(ui, range, phase)
            .map_err(|why| format!("{why}; reference camera {}, readings {:?}", self.camera.describe(), self.labels))?;
        if !self.camera.unchanged(&current.camera) || self.labels != current.labels {
            return Err(self.mismatch(&current, phase));
        }
        Ok(())
    }

    fn mismatch(&self, current: &Self, phase: &str) -> String {
        format!(
            "{phase}: Baseline camera or readings changed from ({}, {:?}) to ({}, {:?})",
            self.camera.describe(),
            self.labels,
            current.camera.describe(),
            current.labels
        )
    }
}
