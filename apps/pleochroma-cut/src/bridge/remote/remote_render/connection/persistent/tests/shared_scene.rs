//! The scene a request shares with the chunks of its epoch.

use super::*;

/// The connection thread makes the copy the message needs and leaves a shared scene alone; the
/// only reference is moved into the message.
#[test]
fn the_wire_request_carries_the_shared_scene() {
    let commands = Arc::new(ConnectionCommands::new(|| true));
    let handle = RemoteConnectionHandle {
        worker: WorkerSettings::default(),
        commands: Arc::clone(&commands),
    };
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let mut state = scene_state_for_job(&snapshot, 1, 1);
    state.yaw = 0.5;
    let scene = Arc::new(state);
    let welcome = fixture_welcome();
    let send = |request: RemoteRenderRequest| {
        let running = handle
            .render(request, Arc::new(Mutex::new(Accumulator::new(1, 1))), |_| {})
            .unwrap();
        let (_current, wire) = dispatch_fixture(&welcome, &commands);
        let mut input = wire.as_slice();
        let ClientMessage::RenderRequest(sent) = read_control_message(&mut input).unwrap() else {
            panic!("a render request");
        };
        (running, sent.scene.yaw.to_bits())
    };

    let mut shared = scene_at(&scene, 1);
    shared.scene = Arc::clone(&scene);
    let (_first, sent_yaw) = send(shared);
    assert_eq!(sent_yaw, 0.5_f32.to_bits(), "copied");
    assert_eq!(Arc::strong_count(&scene), 1);
    assert_eq!(scene.yaw.to_bits(), 0.5_f32.to_bits());

    let mut only = scene_at(&scene, 2);
    only.scene = scene;
    let (_second, sent_yaw) = send(only);
    assert_eq!(sent_yaw, 0.5_f32.to_bits(), "moved");
}
