//! The scene the chunks of one epoch are asked with.

use super::super::testing::Rig;
use crate::{
    bridge::{remote::remote_render::SentCommand, render_thread::RenderContext},
    settings::{LiveComputeTarget, LiveTransfer},
};
use pleochroma_net::SceneState;
use std::sync::Arc;

/// The scene of the one render sent since the last call.
fn next_scene(rig: &mut Rig) -> Arc<SceneState> {
    let scenes: Vec<Arc<SceneState>> = rig
        .sent()
        .iter()
        .filter_map(|command| {
            if let SentCommand::Render(render) = command {
                Some(Arc::clone(&render.request.scene))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(scenes.len(), 1, "one render");
    Arc::clone(&scenes[0])
}

#[test]
fn all_chunks_of_an_epoch_share_one_scene() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    rig.move_camera();
    rig.settle();
    let first = next_scene(&mut rig);
    rig.connected();
    rig.frame(8);
    rig.done();
    let second = next_scene(&mut rig);
    assert!(Arc::ptr_eq(&first, &second));

    rig.move_camera();
    rig.settle();
    let third = next_scene(&mut rig);
    assert!(!Arc::ptr_eq(&first, &third));
    assert_eq!(
        third.yaw.to_bits(),
        RenderContext::lock(&rig.ctx).yaw.to_bits()
    );
    assert_ne!(third.yaw.to_bits(), first.yaw.to_bits());
}
