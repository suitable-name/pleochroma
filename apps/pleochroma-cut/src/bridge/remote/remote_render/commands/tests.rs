use super::{
    super::types::{HandleKind, RemoteRenderHandle},
    *,
};
use crate::settings::WorkerSettings;
use std::{
    sync::{
        Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

fn queued_render(request_id: u32, scene: &pleochroma_net::SceneState) -> ConnectionCommand {
    ConnectionCommand::Render(Box::new(RenderCommand {
        request: RemoteRenderRequest {
            worker: WorkerSettings::default(),
            request_id,
            scene: Arc::new(scene.clone()),
            first_sample: 0,
            samples: 8,
            width: 1,
            height: 1,
            intent: pleochroma_net::messages::RequestIntent::Interactive,
            display_only: false,
        },
        accumulator: Arc::new(Mutex::new(Accumulator::new(1, 1))),
        on_update: Box::new(|_| panic!("coalescing does not run callbacks")),
    }))
}

fn default_scene() -> pleochroma_net::SceneState {
    use crate::bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        render_thread::RenderContext,
    };

    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    scene_state_for_job(&snapshot, 1, 1)
}

#[test]
fn an_interleaved_outage_burst_keeps_only_the_latest_render_and_all_controls_in_order() {
    let scene = default_scene();
    let commands = ConnectionCommands::new(|| true);
    for id in 1..100 {
        assert!(commands.push(queued_render(id, &scene)));
        assert!(commands.push(ConnectionCommand::Cancel { request_id: id }));
    }
    assert!(commands.push(queued_render(100, &scene)));
    assert!(commands.push(ConnectionCommand::Cancel { request_id: 0 }));
    for expected in 1..100 {
        assert!(
            matches!(commands.next(true), Ok(Some(ConnectionCommand::Cancel { request_id }))
            if request_id == expected)
        );
    }
    assert!(
        matches!(commands.next(true), Ok(Some(ConnectionCommand::Render(cmd)))
        if cmd.request.request_id == 100)
    );
    assert!(matches!(
        commands.next(true),
        Ok(Some(ConnectionCommand::Cancel { request_id: 0 }))
    ));
    assert!(matches!(commands.next(true), Ok(None)));
    commands.close();
    assert!(!commands.push(queued_render(101, &scene)));
    assert!(commands.superseded_while_dialing(100));
}

#[test]
fn the_callers_check_may_use_the_queue_itself() {
    let free = Arc::new(AtomicBool::new(false));
    let commands = Arc::new_cyclic(|weak: &Weak<ConnectionCommands>| {
        let weak = weak.clone();
        let free = Arc::clone(&free);
        ConnectionCommands::new(move || {
            if let Some(commands) = weak.upgrade() {
                free.store(commands.pending.try_lock().is_ok(), Ordering::SeqCst);
            }
            true
        })
    });

    free.store(false, Ordering::SeqCst);
    assert!(!commands.superseded_while_dialing(1));
    assert!(free.load(Ordering::SeqCst));

    free.store(false, Ordering::SeqCst);
    assert!(commands.is_open_and_current());
    assert!(free.load(Ordering::SeqCst));

    free.store(false, Ordering::SeqCst);
    assert!(commands.is_current());
    assert!(free.load(Ordering::SeqCst));
}

#[test]
fn a_dial_is_superseded_by_a_newer_render_its_own_cancel_a_new_endpoint_and_a_closed_queue() {
    let scene = default_scene();

    let empty = ConnectionCommands::new(|| true);
    assert!(!empty.superseded_while_dialing(7));

    let own_cancel = ConnectionCommands::new(|| true);
    assert!(own_cancel.push(ConnectionCommand::Cancel { request_id: 7 }));
    assert!(own_cancel.superseded_while_dialing(7));

    let other_cancel = ConnectionCommands::new(|| true);
    assert!(other_cancel.push(ConnectionCommand::Cancel { request_id: 6 }));
    assert!(!other_cancel.superseded_while_dialing(7));

    let newer_render = ConnectionCommands::new(|| true);
    assert!(newer_render.push(queued_render(8, &scene)));
    assert!(newer_render.superseded_while_dialing(7));

    let closed = ConnectionCommands::new(|| true);
    closed.close();
    assert!(closed.superseded_while_dialing(7));

    let new_endpoint = ConnectionCommands::new(|| false);
    assert!(new_endpoint.superseded_while_dialing(7));
}

#[test]
fn either_end_closes_the_queue() {
    let ends = || {
        let commands = Arc::new(OneShotCommands::default());
        (OneShotEnd(Arc::clone(&commands)), OneShotEnd(Arc::clone(&commands)), commands)
    };

    let (_handle_end, _thread_end, commands) = ends();
    assert!(!commands.stopped());
    assert!(commands.push(RemoteCommand::Cancel));
    assert!(commands.cancelled() && commands.stopped());
    assert!(commands.push(RemoteCommand::Contribute(vec![Vec3::ONE])));
    assert!(matches!(commands.next(), Some(RemoteCommand::Cancel)));
    assert!(matches!(commands.next(), Some(RemoteCommand::Contribute(sum)) if sum == [Vec3::ONE]));
    assert!(commands.next().is_none());
    assert!(commands.cancelled() && commands.stopped() && !commands.closed());

    let (handle_end, thread_end, commands) = ends();
    drop(thread_end);
    assert!(!commands.push(RemoteCommand::Cancel));
    let handle = RemoteRenderHandle(HandleKind::OneShot(handle_end));
    assert!(!handle.contribute(Vec::new()));
    assert!(commands.closed());

    let (handle_end, _thread_end, commands) = ends();
    assert!(commands.push(RemoteCommand::Cancel));
    drop(handle_end);
    assert!(matches!(commands.next(), Some(RemoteCommand::Cancel)));
    assert!(commands.next().is_none());
    assert!(commands.stopped());
}

#[test]
fn a_command_wakes_a_waiting_owner_and_one_that_came_before_is_not_lost() {
    let wake = Wake::default();
    wake.raise();
    wake.wait_until(None);
    wake.wait_until(Some(Instant::now()));
    assert!(!*wake.raised.lock().unwrap());

    let (ended, woken) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            wake.wait_until(None);
            ended.send(()).expect("the test listens");
        });
        wake.raise();
        woken.recv().expect("the wait ends");
    });

    let one_shot = OneShotCommands::default();
    assert!(one_shot.push(RemoteCommand::Cancel));
    one_shot.wake().wait_until(None);
    one_shot.close();
    one_shot.wake().wait_until(None);
    let live = ConnectionCommands::new(|| true);
    assert!(live.push(ConnectionCommand::Cancel { request_id: 1 }));
    live.wake().wait_until(None);
    live.close();
    live.wake().wait_until(None);
}

#[test]
fn a_render_waits_for_an_arriving_picture_and_a_cancel_does_not() {
    let scene = default_scene();
    let commands = ConnectionCommands::new(|| true);
    assert!(commands.push(ConnectionCommand::Cancel { request_id: 1 }));
    assert!(commands.push(queued_render(2, &scene)));
    assert!(commands.push(ConnectionCommand::Cancel { request_id: 2 }));
    assert!(matches!(
        commands.next(false),
        Ok(Some(ConnectionCommand::Cancel { request_id: 1 }))
    ));
    assert!(matches!(commands.next(false), Ok(None)));
    assert!(matches!(
        commands.next(true),
        Ok(Some(ConnectionCommand::Render(cmd))) if cmd.request.request_id == 2
    ));
    assert!(matches!(
        commands.next(true),
        Ok(Some(ConnectionCommand::Cancel { request_id: 2 }))
    ));
    assert!(matches!(commands.next(false), Ok(None)));
    commands.close();
    assert!(matches!(commands.next(false), Err(())));
}
