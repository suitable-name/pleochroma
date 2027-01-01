//! A live dispatch applies the exports' scene-compatibility rule.

use super::settle::scene_refusal;
use crate::bridge::{
    export_thread::SceneSnapshot,
    remote::{guard::RemoteRefusal, guard_fixtures::material_with_unwireable_inclusions},
    render_thread::RenderContext,
};
use pleochroma::optics::materials::{GemMaterial, ametrine_zoning};
use std::sync::Mutex;

/// A stone whose inclusions the wire record cannot hold is refused for the live remote (the
/// remote would trace it without them and the result would be summed with the locally traced
/// half), a zoned stone only where the remote is known not to take zones, and an ordinary stone
/// stays on the remote.
#[test]
fn a_live_dispatch_of_unwireable_inclusions_is_refused_and_an_ordinary_stone_is_not() {
    let captured = |material_override| {
        SceneSnapshot::capture(&Mutex::new(RenderContext {
            material_override,
            ..RenderContext::default()
        }))
        .expect("the scene resolves")
    };
    let unwireable = captured(Some(material_with_unwireable_inclusions()));
    assert_eq!(
        scene_refusal(&unwireable, None),
        Err(RemoteRefusal::UnrepresentableInclusions)
    );

    assert_eq!(scene_refusal(&captured(None), Some(false)), Ok(()));

    let zoned = captured(Some(
        GemMaterial::diamond().with_zoning(ametrine_zoning()),
    ));
    assert_eq!(
        scene_refusal(&zoned, Some(false)),
        Err(RemoteRefusal::NoZoningSupport)
    );
    assert_eq!(scene_refusal(&zoned, Some(true)), Ok(()));
    assert_eq!(scene_refusal(&zoned, None), Ok(()));
}
