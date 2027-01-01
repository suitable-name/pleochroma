//! Where the lesson panel stands: written to the browser storage and put back at start-up.

use super::{SAVE, SAVE_DEBOUNCE, push_guide, step_entered, web_guide, with};
use crate::{
    GuideModel,
    app::{Ctx, persist},
};
use pleochroma_web_core::{
    guide::{GUIDE_KEY, GuideProgress},
    storage_keys::{GuidePlace, guide_place_key},
};
use slint::{ComponentHandle, TimerMode};

/// The guide's place as the panel holds it now.
fn place_of(guide: &GuideModel<'_>) -> GuidePlace {
    GuidePlace {
        guide: guide.get_guide_id().to_string(),
        open: guide.get_open(),
        step: usize::try_from(guide.get_step_index()).unwrap_or(0),
        collapsed: guide.get_collapsed(),
        float_placed: guide.get_float_placed(),
        float_x: guide.get_float_x(),
        float_y: guide.get_float_y(),
    }
    .sanitized()
}

/// Writes the guide's place to the browser storage after a moment of quiet. Nothing is written
/// before a lesson has been started.
pub(super) fn schedule_save(ctx: &Ctx) {
    let weak = ctx.ui.clone();
    SAVE.with(|timer| {
        timer.start(TimerMode::SingleShot, SAVE_DEBOUNCE, move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let guide = ui.global::<GuideModel>();
            if guide.get_guide_id().is_empty() {
                return;
            }
            let key = guide_place_key();
            match place_of(&guide).to_json() {
                Ok(json) => persist::write(&key, &json),
                Err(e) => persist::discard(&key, &e),
            }
        });
    });
}

/// The stored place: the v2 entry, else the legacy `GUIDE_KEY` progress. An entry that does
/// not parse is removed.
fn stored_place() -> Option<GuidePlace> {
    let key = guide_place_key();
    if let Some(text) = persist::read(&key) {
        return match GuidePlace::from_json(&text) {
            Ok(place) => Some(place),
            Err(e) => {
                persist::discard(&key, &e);
                None
            }
        };
    }
    let text = persist::read(GUIDE_KEY)?;
    match GuideProgress::from_json(&text) {
        Ok(legacy) => Some(GuidePlace::from_legacy(&legacy)),
        Err(e) => {
            persist::discard(GUIDE_KEY, &e);
            None
        }
    }
}

/// Puts the stored place back (lesson, open, step, collapsed, panel position) and checks the
/// restored step's goal against the restored design.
///
/// Call once at start-up, after the design has been restored and pushed. A lesson the browser no
/// longer offers stays closed.
pub fn restore(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(place) = stored_place() else {
        return;
    };
    let Some(guide) = web_guide(&place.guide) else {
        return;
    };
    push_guide(&ui, &guide);
    let step = place.step_within(guide.steps.len());
    with(|rt| {
        rt.run += 1;
        rt.active = Some(guide);
        rt.events.clear();
    });
    let model = ui.global::<GuideModel>();
    model.set_step_index(i32::try_from(step).unwrap_or(0));
    model.set_collapsed(place.collapsed);
    model.set_float_placed(place.float_placed);
    model.set_float_x(place.float_x);
    model.set_float_y(place.float_y);
    model.set_open(place.open);
    if place.open {
        step_entered(ctx);
    }
}
