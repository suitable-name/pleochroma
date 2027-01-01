use super::{Engine, PrepareCell, PrepareStep};

#[test]
fn prepare_timestamps_are_isolated_from_concurrent_reporter_resets() {
    use std::{sync::Barrier, thread};

    let measured = PrepareCell::new();
    let unrelated = PrepareCell::new();
    let checkpoint = Barrier::new(2);
    measured.set(
        Engine::PathTraced,
        PrepareStep::BuildingShaders,
        0,
        18,
        || 100,
    );

    thread::scope(|scope| {
        let other = scope.spawn(|| {
            checkpoint.wait();
            unrelated.set(Engine::PathTraced, PrepareStep::Uploading, 0, 1, || 400);
            unrelated.clear(Engine::PathTraced);
            unrelated.set(
                Engine::PathTraced,
                PrepareStep::BuildingShaders,
                1,
                2,
                || 600,
            );
            checkpoint.wait();
        });

        checkpoint.wait();
        measured.set(
            Engine::PathTraced,
            PrepareStep::BuildingShaders,
            3,
            18,
            || 900,
        );
        checkpoint.wait();
        other.join().expect("unrelated reporter");

        let observed = measured.get();
        assert_eq!(
            (observed.done, observed.total, observed.start_ms),
            (3, 18, 100)
        );
        assert_eq!(unrelated.get().start_ms, 600);
        assert_ne!(
            observed,
            unrelated.get(),
            "a shared progress cell loses the measured start"
        );
    });

    measured.set(Engine::PathTraced, PrepareStep::Uploading, 0, 1, || 1_000);
    assert_eq!(measured.get().start_ms, 1_000);
    measured.set(Engine::RayTraced, PrepareStep::Uploading, 0, 1, || 2_000);
    assert_eq!(measured.get().start_ms, 2_000);
    measured.clear(Engine::PathTraced);
    assert_eq!(measured.get().step, PrepareStep::Uploading);
    measured.clear(Engine::RayTraced);
    let idle = measured.get();
    assert_eq!(idle.step, PrepareStep::Idle);
    assert_eq!((idle.done, idle.total, idle.start_ms), (0, 0, 0));
}

#[test]
fn a_private_preview_freezes_its_timestamp_until_lifted() {
    let measured = PrepareCell::new();
    let unrelated = PrepareCell::new();
    measured.set_preview(Some((3, 18)), || 40);
    measured.set(Engine::RayTraced, PrepareStep::Uploading, 0, 4, || 70);
    unrelated.set_preview(Some((8, 24)), || 90);
    let preview = measured.get();
    assert_eq!(preview.engine, Engine::PathTraced);
    assert_eq!(preview.step, PrepareStep::BuildingShaders);
    assert_eq!((preview.done, preview.total, preview.start_ms), (3, 18, 40));

    measured.set_preview(None, || panic!("lifting a preview needs no timestamp"));
    assert_eq!(measured.preview(), None);
    assert_eq!(measured.get().engine, Engine::RayTraced);
    assert_eq!(measured.get().start_ms, 70);
    assert_eq!(unrelated.get().start_ms, 90);
}
