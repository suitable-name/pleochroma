//! The merge probe: whether a tier row has a partner, for the row menu's "Merge with" item.

use crate::gui::messages::MessageKind;
use std::sync::{Arc, atomic::Ordering};

use pleochroma_cut_core::explore::BaseAnalysis;
use pleochroma_editor::HistoryDesignId;
use slint::ComponentHandle;

use super::{
    opening::merge_partners_while,
    types::to_i32,
    window::{
        BaseKey, OpenDesign, PROBE_SERIAL, base_key, cached_base, design_is, gravity_of,
        held_masts, keep_base, material_of, open_design, services,
    },
};
use crate::{
    MainWindow, PathBuilderModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::CancelOnDrop,
        show_toast,
        thread_start::{refusal_sentence, start_view_worker},
    },
};

crate::gui::window_local::window_local! {
    static PROBE: Option<CancelOnDrop>, holds: |_| false;
}

/// Cancels the active probe and invalidates any queued answer.
pub(super) fn retire_probe() -> u64 {
    PROBE.set(None);
    PROBE_SERIAL.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
}

/// What the probe's worker found, with what it was asked for.
pub(super) struct ProbeAnswer {
    pub(super) serial: u64,
    pub(super) tier: i32,
    pub(super) partners: usize,
    pub(super) design_id: HistoryDesignId,
    pub(super) key: Option<BaseKey>,
    pub(super) base: Option<Arc<BaseAnalysis>>,
}

/// Puts the answer into the row menu, unless a newer menu asked or another design is open.
pub(super) fn land_probe(ui: &MainWindow, answer: &ProbeAnswer) {
    if PROBE_SERIAL.load(Ordering::SeqCst) != answer.serial {
        return;
    }
    PROBE.set(None);
    let Some(services) = services() else {
        return;
    };
    if !design_is(&services, &answer.design_id) {
        return;
    }
    if let Some(base) = &answer.base {
        keep_base(answer.key.as_ref(), base);
    }
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_probe_partners(to_i32(answer.partners));
    model.set_builder_probe_tier(answer.tier);
}

/// Finds out whether the tier row `tier` has a merge partner, for the row menu's "Merge with" item.
///
/// The answer arrives in `builder_probe_tier` and `builder_probe_partners`; until then
/// `builder_probe_tier` is -1 and the item stays usable.
pub(super) fn start_probe(ui: &MainWindow, tier: i32) {
    let Some(held) = services() else {
        return;
    };
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_probe_tier(-1);
    let serial = retire_probe();
    let Some(OpenDesign {
        design,
        generation,
        id: design_id,
    }) = open_design(&held)
    else {
        return;
    };
    let Some(row) = usize::try_from(tier)
        .ok()
        .filter(|&row| row < design.tiers.len())
    else {
        model.set_builder_probe_partners(0);
        model.set_builder_probe_tier(tier);
        return;
    };
    let masts = held_masts(&held, generation, &design);
    let Ok(material) = material_of(&design, &RenderContext::custom_catalog(&held.render_ctx), masts.as_deref()) else {
        // An unresolvable material has no analysis and so no partner; Merge is refused with the
        // sentence when the window opens.
        model.set_builder_probe_partners(0);
        model.set_builder_probe_tier(tier);
        return;
    };
    let key = base_key(&held, generation, &material);
    let cached = cached_base(key.as_ref());
    let gravity = gravity_of(&held, &design);
    let ui_weak = ui.as_weak();
    let owner = CancelOnDrop::new();
    let cancel = owner.shared();
    let started = start_view_worker("manual-paths-probe", move || {
        if cancel.load(Ordering::Acquire) {
            return;
        }
        let base = cached.or_else(|| {
            BaseAnalysis::build_while(&design, &material, gravity, &cancel).map(Arc::new)
        });
        let partners = base
            .as_ref()
            .and_then(|base| merge_partners_while(base, row, &cancel))
            .map_or(0, |partners| partners.len());
        if cancel.load(Ordering::Acquire) {
            return;
        }
        let answer = ProbeAnswer {
            serial,
            tier,
            partners,
            design_id,
            key,
            base,
        };
        let _ = ui_weak.upgrade_in_event_loop(move |ui| land_probe(&ui, &answer));
    });
    // The item stays usable (`builder_probe_tier` is -1); the next menu asks again.
    if let Err(error) = started {
        let what = "The tier's merge partners could not be looked up";
        show_toast(ui, &refusal_sentence(what, &error), MessageKind::Warning);
    } else {
        PROBE.set(Some(owner));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::window_local::release_all;

    #[test]
    fn replacing_or_releasing_the_probe_cancels_the_owned_flag() {
        let install = || {
            let owner = CancelOnDrop::new();
            let flag = owner.shared();
            PROBE.set(Some(owner));
            flag
        };

        let earlier = install();
        let serial = PROBE_SERIAL.load(Ordering::SeqCst);
        assert_ne!(retire_probe(), serial);
        assert!(earlier.load(Ordering::Acquire));

        let later = install();
        assert!(!later.load(Ordering::Acquire));
        release_all();
        assert!(later.load(Ordering::Acquire));
        assert!(PROBE.peek(Option::is_none));
    }
}
