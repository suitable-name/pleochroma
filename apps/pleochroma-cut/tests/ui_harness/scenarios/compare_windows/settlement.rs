//! Current frame and display observations for Compare's two surfaces.

use crate::support::{Ctx, app::wait_until};
use pleochroma_cut::{
    CompareModel,
    harness_support::{CompareSurface, SettledCompareView, settled_compare_view},
};
use slint::{Image, SharedString};
use std::time::Duration;

#[derive(PartialEq)]
pub(super) struct Pair {
    /// The backend session and camera of these two displayed frames.
    pub(super) view: SettledCompareView,
    status: SharedString,
    labels: [SharedString; 2],
    mode: i32,
    sizes: [(u32, u32); 2],
    pictures: [Vec<u8>; 2],
}

impl Pair {
    pub(super) fn read(surface: CompareSurface, model: &CompareModel<'_>) -> Result<Self, String> {
        let view = settled_compare_view(surface)?;
        if !model.get_is_open() {
            return Err("the comparison is not open in its model".to_owned());
        }
        let status = model.get_status();
        let labels = [model.get_before_label(), model.get_after_label()];
        if status.is_empty() || labels.iter().any(SharedString::is_empty) {
            return Err(format!("incomplete display: status {status:?}, sides {labels:?}"));
        }
        let before = picture(&model.get_before_image(), "before")?;
        let after = picture(&model.get_after_image(), "after")?;
        Ok(Self {
            view,
            status,
            labels,
            mode: model.get_mode_index(),
            sizes: [before.0, after.0],
            pictures: [before.1, after.1],
        })
    }

    pub(super) fn same_display(&self, other: &Self) -> bool {
        self.status == other.status
            && self.labels == other.labels
            && self.mode == other.mode
            && self.sizes == other.sizes
            && self.pictures == other.pictures
    }

    pub(super) fn turned(&self, from: &Self) -> bool {
        self.view.session == from.view.session
            && self.view.generation > from.view.generation
            && self.view.pose != from.view.pose
            && self.view.renderer == from.view.renderer
            && self.status == from.status
            && self.labels == from.labels
            && self.mode == from.mode
            && self.sizes == from.sizes
            && self.pictures[0] != from.pictures[0]
    }

    pub(super) fn description(&self) -> String {
        format!(
            "{:?} with {:?} at {:?}, status {:?}",
            self.view, self.labels, self.sizes, self.status
        )
    }
}

fn picture(image: &Image, side: &str) -> Result<((u32, u32), Vec<u8>), String> {
    let dimensions = image.size();
    let pixels = image
        .to_rgba8()
        .filter(|pixels| !pixels.as_bytes().is_empty())
        .ok_or_else(|| format!("no {side} image for {dimensions:?}"))?;
    Ok(((dimensions.width, dimensions.height), pixels.as_bytes().to_vec()))
}

pub(super) fn wait_for_pair(
    ctx: &mut Ctx<'_>,
    step: &str,
    timeout: Duration,
    surface: CompareSurface,
    model: &CompareModel<'_>,
    matches: impl Fn(&Pair) -> bool,
) -> Option<Pair> {
    let mut reading = Err("no read attempted".to_owned());
    let found = wait_until(timeout, || {
        reading = Pair::read(surface, model);
        reading.as_ref().is_ok_and(&matches)
    });
    let why = if found {
        String::new()
    } else {
        match &reading {
            Ok(pair) => format!("{surface:?} has {}", pair.description()),
            Err(why) => format!("{surface:?}: {why}, status {:?}", model.get_status()),
        }
    };
    ctx.expect(found, step, why)
        .then(|| reading.ok())
        .flatten()
}
