//! Connects the live tier repeater to its observer and measures its visible area.

use super::{TIER_PITCH, tier_list};
use crate::support::HarnessApp;
use pleochroma_cut::{MainWindow, TierDelegateProbe, harness_support::tier_work::Probe};
use slint::ComponentHandle;
use std::collections::BTreeSet;

pub(super) fn observe(ui: &MainWindow) -> Probe {
    let probe = Probe::default();
    let global = ui.global::<TierDelegateProbe>();
    let mounts = probe.clone();
    global.on_mount(move |identity| mounts.mount(&identity));
    let reuses = probe.clone();
    global.on_rebind(move |token, identity| reuses.rebind(token, &identity));
    global.set_observing(true);
    probe
}

#[derive(Debug)]
pub(super) struct Viewport {
    pub(super) rows: BTreeSet<usize>,
    pub(super) bound: usize,
}

/// Ordinary wheel layout has no persistent overscan. Allow the leading and trailing straddlers
/// in Slint's `ListView` (one row beyond the ceiling of viewport height divided by row pitch).
pub(super) fn viewport(app: &HarnessApp) -> Option<Viewport> {
    let list = tier_list(app)?;
    let top = list.absolute_position().y;
    let height = list.size().height;
    if height <= 0.0 {
        return None;
    }
    let bound = 1 + (0..=u16::MAX)
        .take_while(|&rows| f32::from(rows) * TIER_PITCH < height)
        .count();
    let rows = list.query_descendants().match_inherits("TierTableRow").find_all()
        .into_iter()
        .filter_map(|row| {
            let y = row.absolute_position().y;
            if y >= top + height || y + row.size().height <= top {
                return None;
            }
            let label = row.accessible_label()?;
            let (number, name) = label.strip_prefix("Tier ")?.split_once(", ")?;
            let index: usize = name.strip_prefix("Stone ")?.split(',').next()?.parse().ok()?;
            let number: usize = number.parse().ok()?;
            (number == index + 1).then_some(number)
        })
        .collect();
    Some(Viewport { rows, bound })
}
