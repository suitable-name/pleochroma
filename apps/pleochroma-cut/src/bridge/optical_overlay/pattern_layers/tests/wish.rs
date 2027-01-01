//! The layer that goes on with a look: which look it waits for, when it is forgotten, and how it
//! waits for the design to hold the picture.

use super::*;
use crate::bridge::{
    optical_overlay::{Beat, press_layer},
    render_thread::PlanesOwner,
};
use pleochroma_editor::explore_view::RockLayer;

const VIEWER: RockLayer = RockLayer::ViewerReflection;

#[test]
fn a_layer_waits_only_for_the_look_it_was_asked_with() {
    let first = stone(&RenderContext::default());
    let other = stone(&sapphire_ctx());
    let good = |stone: &StoneInputs, _: &JobControl| Ok(looked(stone, CellState::Lit));
    let bad = |_: &StoneInputs, _: &JobControl| Err(NoPattern::NoStone);
    let pressed = || {
        let mut state = State::new();
        state.look_for_with(Ok(Arc::clone(&first)), VIEWER, good);
        state
    };

    let mut state = pressed();
    assert_eq!(state.take_wanted(), None, "not landed");
    land(&mut state);
    assert_eq!(state.take_wanted(), Some(VIEWER));
    assert_eq!(state.take_wanted(), None, "once");

    let mut state = pressed();
    state.keep_current(&other);
    state.look_with(Ok(Arc::clone(&other)), good);
    land(&mut state);
    assert_eq!(state.take_wanted(), None, "another stone");

    let mut state = State::new();
    state.look_for_with(Ok(Arc::clone(&first)), VIEWER, bad);
    land(&mut state);
    state.look_with(Ok(Arc::clone(&first)), good);
    land(&mut state);
    assert_eq!(state.take_wanted(), None, "the look failed");

    let mut state = pressed();
    state.forget_wanted();
    land(&mut state);
    assert_eq!(state.take_wanted(), None, "switched off");

    let mut state = sensed_state(&first, CellState::Lit);
    state.look_for_with(Ok(Arc::clone(&first)), VIEWER, good);
    assert_eq!(state.take_wanted(), Some(VIEWER), "a stack is there");

    let mut state = sensed_state(&first, CellState::Lit);
    state.look_for(Err("why".to_owned()), VIEWER);
    assert_eq!(state.take_wanted(), None, "refused");

    let mut state = pressed();
    state.look_for_with(Ok(Arc::clone(&first)), RockLayer::StaticWhenRocked, good);
    land(&mut state);
    assert_eq!(state.take_wanted(), Some(RockLayer::StaticWhenRocked));
    assert_eq!(state.take_wanted(), None);
}

#[test]
fn a_landed_look_switches_its_layer_on() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let first = stone(&RenderContext::default());
        let good = |stone: &StoneInputs, _: &JobControl| Ok(looked(stone, CellState::Lit));
        let layers = || {
            (
                optical.get_viewer_reflection(),
                optical.get_static_when_rocked(),
            )
        };
        let clear = || {
            optical.set_viewer_reflection(false);
            optical.set_static_when_rocked(false);
        };
        for (layer, expected) in [
            (VIEWER, (true, false)),
            (RockLayer::StaticWhenRocked, (false, true)),
        ] {
            clear();
            let mut state = State::new();
            state.look_for_with(Ok(Arc::clone(&first)), layer, good);
            land(&mut state);
            show_state(&ui, &mut state);
            assert_eq!(layers(), expected, "{layer:?}");
        }

        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut c = Controller::new();
        c.patterns.look_for_with(Ok(first), VIEWER, good);
        optical.set_enabled(false);
        clear();
        tick_controller(&ui, &mut c, &ctx);
        land(&mut c.patterns);
        show_state(&ui, &mut c.patterns);
        assert_eq!(layers(), (false, false), "switched off");
    });
}

#[test]
fn a_layer_waits_until_the_design_holds_the_picture() {
    let row = PlanesOwner::Catalogue { entry_id: 5 };
    let design = PlanesOwner::Editor { generation: 3 };
    let waits = || {
        let mut state = State::new();
        state.wait_for_design(VIEWER, row);
        assert!(state.busy());
        state
    };

    let mut state = waits();
    assert_eq!(state.design_arrived(row), None);
    assert!(state.busy(), "the row still holds the picture");

    let mut state = waits();
    assert_eq!(state.design_arrived(design), Some(VIEWER));
    assert_eq!(state.design_arrived(design), None);
    assert!(!state.busy());

    let mut state = waits();
    let next = PlanesOwner::Catalogue { entry_id: 6 };
    assert_eq!(state.design_arrived(next), None);
    assert_eq!(state.design_arrived(design), None);
    assert!(!state.busy());

    let mut state = waits();
    state.forget_wanted();
    assert_eq!(state.design_arrived(design), None);
    assert!(!state.busy());

    let mut state = State::new();
    assert_eq!(state.design_arrived(design), None);
    assert!(!state.busy());

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        optical.set_enabled(true);
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&ctx).planes_owner = PlanesOwner::Catalogue { entry_id: 5 };
        let mut c = Controller::new();
        press_layer(&ui, &mut c, &ctx, VIEWER);
        assert_eq!(tick_controller(&ui, &mut c, &ctx), Beat::Continue);
        assert!(!optical.get_pattern_looking());
        assert_eq!(optical.get_pattern_note().as_str(), "");

        {
            let mut held = RenderContext::lock(&ctx);
            held.planes_owner = PlanesOwner::Editor { generation: 1 };
            held.active_planes = Arc::new(Vec::new());
        }
        tick_controller(&ui, &mut c, &ctx);
        assert_eq!(optical.get_pattern_note().as_str(), NOTE_NO_STONE);
        assert!(!c.patterns.busy());

        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&ctx).planes_owner = PlanesOwner::Editor { generation: 1 };
        let mut c = Controller::new();
        let fault = crate::harness_support::refuse_next_thread("optical-look");
        press_layer(&ui, &mut c, &ctx, VIEWER);
        assert!(fault.reached(), "the design holds the picture: no wait");
        assert!(!c.patterns.busy());
    });
}
