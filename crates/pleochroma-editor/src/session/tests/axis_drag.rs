//! One Crystal Axis handle drag is one undo step, however long the pointer rests.

use super::*;
use crate::manipulate::crystal_axis::{AXIS_DRAG_COALESCE_KEY, AxisHandle, AxisView, begin};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::MaterialSelection;
use std::time::Duration;

/// A session over a Sapphire design: the default design's material set to Sapphire, whose
/// effects are the material's own (As Material).
fn sapphire_session() -> (EditorSession, GemMaterial) {
    let mut session = EditorSession::fresh();
    let mut material = MaterialSelection::none();
    material.name = Some("Sapphire".to_owned());
    session
        .apply(Edit::SetMaterial {
            material: Box::new(material),
        })
        .expect("Sapphire is a built-in material");
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    (session, sapphire)
}

/// Three moves of one Crystal Axis drag, each five seconds apart on the page clock, stay one
/// undo step: every edit carries the gesture's own clock reading from the press, so the
/// coalescing window never splits the gesture. One undo then puts the stone back on the
/// material's axis, because the gesture's first edit switched the axis on for this stone.
#[test]
fn an_axis_drag_is_one_undo_step() {
    let (mut session, sapphire) = sapphire_session();
    assert!(!session.design.render_effects.c_axis_override_enabled);
    let view = AxisView::Profile {
        center: (200.0, 150.0),
        scale: 40.0,
        offset: (0.0, 0.0),
    };
    let length = 1.0;
    let press = ms(0);
    let start = session.design.render_effects;
    let drag = begin(
        AxisHandle::Axis,
        &start,
        &sapphire,
        &view,
        length,
        (0.0, -40.0),
        press,
    )
    .expect("Sapphire has a crystal axis");
    let mut page_clock = press;
    for point in [(240.0, 120.0), (160.0, 120.0), (200.0, 140.0)] {
        // The page clock moves on past the 1.5 s coalescing window between the moves.
        page_clock += Duration::from_secs(5);
        assert!(page_clock.saturating_sub(press) > Duration::from_millis(1500));
        let effects = drag
            .effects_at(&sapphire, &view, length, point)
            .expect("the pointer names a direction");
        session
            .apply_coalescing(
                Edit::SetRenderEffects { effects },
                AXIS_DRAG_COALESCE_KEY,
                drag.gesture_now,
            )
            .expect("the turned axis is written");
    }
    assert!(session.design.render_effects.c_axis_override_enabled);
    session.end_coalesce_run();
    let undone = session.undo().expect("there is a step to undo");
    assert!(undone.is_some(), "the drag is a step in the history");
    assert!(!session.design.render_effects.c_axis_override_enabled);
}
