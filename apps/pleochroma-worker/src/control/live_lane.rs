//! The own render lane while the coordinator runs.
//!
//! Render on this computer, its mode (GPU + CPU and so on) and its thread count are applied to
//! the running coordinator ([`apply`]), and the status reports the lane as it is now
//! ([`overlay`]), so a value that took effect leaves the list of settings that wait for a
//! restart.
//!
//! The own lane is added to or removed from the lane set between jobs: a job that already
//! holds its lanes keeps them, and the change counts from the next assignment (the next job, the
//! next batch lane, the next connection). The CPU thread permit pool is the machine's core count
//! and is not part of the lane: the lane's thread count is read by every trace, so a change is
//! seen by the next one.

use super::status::ServeInfo;
use crate::serve::ServeCore;
use pleochroma_net::admin::status::SettingsPatch;

#[cfg(feature = "worker")]
use crate::{
    cli::ComputeMode,
    coordinator::{Coordinator, OwnLaneSetup, OwnLaneState},
    serve::SettingsSink,
    settings::{CoordinatorSettings, RenderChoice},
};
#[cfg(feature = "worker")]
use pleochroma::renderer::gpu_backend::GpuBackend;
#[cfg(feature = "worker")]
use pleochroma_net::admin::status::RenderMode;
#[cfg(feature = "worker")]
use std::sync::Arc;

/// Whether `patch` sets anything the own lane is made of: render on this computer, its mode,
/// its threads, or the general CPU threads the lane falls back to.
#[must_use]
pub const fn sets_own_lane(patch: &SettingsPatch) -> bool {
    patch.render_enabled.is_some()
        || patch.render_mode.is_some()
        || patch.render_threads.is_some()
        || patch.cpu_threads.is_some()
}

/// The engines the settings' render mode means (the one mapping the saved settings use).
#[cfg(feature = "worker")]
fn compute_mode_of(mode: RenderMode) -> ComputeMode {
    CoordinatorSettings {
        render_mode: RenderChoice::from(mode),
        ..CoordinatorSettings::default()
    }
    .compute_mode()
}

/// What the lane is to be: switched on or off, its engines and its CPU threads.
///
/// With saved settings (a patch from the window or from a remote administrator is saved before
/// it is applied) the saved values are the answer, so the lane follows what the settings file
/// says. Without a settings file the patch is put on top of the lane as it is now.
#[cfg(feature = "worker")]
fn wanted(
    patch: &SettingsPatch,
    now: &OwnLaneState,
    saved: Option<&CoordinatorSettings>,
) -> (bool, ComputeMode, usize) {
    if let Some(saved) = saved {
        return (
            saved.wizard.render,
            saved.compute_mode(),
            saved.lane_threads(),
        );
    }
    let mode = patch
        .render_mode
        .map_or(now.setup.compute_mode, compute_mode_of);
    let threads = patch
        .render_threads
        .or(patch.cpu_threads)
        .map_or(now.setup.threads, |threads| {
            usize::try_from(threads).unwrap_or(0)
        });
    (patch.render_enabled.unwrap_or(now.enabled), mode, threads)
}

/// The GPU backend a lane with `mode` uses, given the one it has (`current`).
///
/// CPU only takes a backend without an adapter, so the lane advertises no GPU; a lane that is
/// on and needs a GPU takes `acquire`'s backend when `current` has none. Nothing is acquired for
/// a lane that is off.
#[cfg(feature = "worker")]
fn gpu_for(
    enabled: bool,
    mode: ComputeMode,
    current: &Arc<GpuBackend>,
    acquire: impl FnOnce() -> Arc<GpuBackend>,
) -> Arc<GpuBackend> {
    let has_adapter = current.adapter_label().is_some();
    if mode == ComputeMode::OnlyCpu {
        if has_adapter {
            Arc::new(GpuBackend::disabled())
        } else {
            Arc::clone(current)
        }
    } else if enabled && !has_adapter {
        acquire()
    } else {
        Arc::clone(current)
    }
}

/// Applies the own-lane fields of `patch` to the running `coordinator`; whether the lane
/// changed.
///
/// One read-modify-write under the lane's writer lock ([`OwnLaneSlot::update`]): `saved` is read
/// inside it, so the last change to arrive is the one that wins, and two changes at once cannot
/// lose each other's fields. `acquire` makes the GPU backend when a lane that needs one has
/// none; it runs only when the lane is switched on or its mode changes.
///
/// [`OwnLaneSlot::update`]: crate::coordinator::OwnLaneSlot::update
#[cfg(feature = "worker")]
pub fn apply(
    coordinator: &Coordinator,
    patch: &SettingsPatch,
    saved: impl FnOnce() -> Option<CoordinatorSettings>,
    acquire: impl FnOnce() -> Arc<GpuBackend>,
) -> bool {
    coordinator.own_slot().update(|now| {
        let saved = saved();
        let (enabled, compute_mode, threads) = wanted(patch, now, saved.as_ref());
        let gpu = if enabled != now.enabled || compute_mode != now.setup.compute_mode {
            gpu_for(enabled, compute_mode, &now.setup.gpu, acquire)
        } else {
            Arc::clone(&now.setup.gpu)
        };
        (
            enabled,
            OwnLaneSetup {
                gpu,
                threads,
                compute_mode,
            },
        )
    })
}

/// The saved settings that say what the lane of a coordinator with `sink` is to be: what `store`
/// reads for one that saves to the settings store, none for a live-only one, whatever this
/// process has loaded.
#[cfg(feature = "worker")]
fn saved_for(
    sink: SettingsSink,
    store: impl FnOnce() -> Option<CoordinatorSettings>,
) -> Option<CoordinatorSettings> {
    match sink {
        SettingsSink::Saved => store(),
        SettingsSink::LiveOnly => None,
    }
}

/// [`apply`] as `serve` does it: the saved settings (of a coordinator whose `sink` is the
/// settings store) say what the lane is to be, and a GPU is acquired for a lane that needs one.
#[cfg(feature = "worker")]
pub fn apply_saved(coordinator: &Coordinator, patch: &SettingsPatch, sink: SettingsSink) -> bool {
    apply(
        coordinator,
        patch,
        || {
            saved_for(sink, || {
                crate::settings::settings_file()
                    .is_some()
                    .then(crate::settings::current)
            })
        },
        || Arc::new(GpuBackend::acquire()),
    )
}

/// `info` with the own-lane facts of `lane` in place of the ones `serve` started with.
#[cfg(feature = "worker")]
#[must_use]
pub fn overlay(info: &ServeInfo, lane: &OwnLaneState) -> ServeInfo {
    ServeInfo {
        render: lane.enabled,
        compute_mode: lane.setup.compute_mode,
        threads: lane.setup.threads,
        ..info.clone()
    }
}

/// The running facts of `handle` with the own lane as it is now: the status and the list of
/// settings that wait for a restart read the lane through this, so they follow a live change.
#[cfg(feature = "worker")]
#[must_use]
pub fn running_info(handle: &ServeCore) -> ServeInfo {
    // The access switches (pairing, announce, render computers, certificates) as they are now ...
    let info = handle.running_info();
    // ... and the own lane as it is now.
    match handle.coordinator.as_ref() {
        Some(coordinator) => overlay(&info, &coordinator.own_slot().state()),
        None => info,
    }
}

/// The running facts of `handle`; a build without render support has no own lane to follow.
#[cfg(not(feature = "worker"))]
#[must_use]
pub fn running_info(handle: &ServeCore) -> ServeInfo {
    handle.running_info()
}

#[cfg(all(test, feature = "worker"))]
mod tests {
    use super::*;
    use crate::{
        control::{settings_view::differing, status::status},
        settings::WizardSwitches,
        test_support::{FAST_LIVENESS, ServerFixture},
    };
    use pleochroma_net::admin::status::SettingField;
    use std::{
        cell::Cell,
        path::{Path, PathBuf},
    };

    fn lane(threads: usize, compute_mode: ComputeMode) -> OwnLaneSetup {
        OwnLaneSetup {
            gpu: Arc::new(GpuBackend::disabled()),
            threads,
            compute_mode,
        }
    }

    fn coordinator(own: Option<OwnLaneSetup>) -> Coordinator {
        Coordinator::new(None, own, 0, 1 << 30)
    }

    fn never_acquire() -> Arc<GpuBackend> {
        panic!("no GPU is acquired here");
    }

    /// The own lane's fields are the ones a patch switches while running.
    #[test]
    fn the_own_lane_fields_of_a_patch_are_recognised() {
        assert!(!sets_own_lane(&SettingsPatch::default()));
        let others = SettingsPatch {
            whole_image_seconds: Some(5),
            display_name: Some("Studio".to_owned()),
            ..SettingsPatch::default()
        };
        assert!(!sets_own_lane(&others));
        for patch in [
            SettingsPatch {
                render_enabled: Some(true),
                ..SettingsPatch::default()
            },
            SettingsPatch {
                render_mode: Some(RenderMode::CpuOnly),
                ..SettingsPatch::default()
            },
            SettingsPatch {
                render_threads: Some(2),
                ..SettingsPatch::default()
            },
            SettingsPatch {
                cpu_threads: Some(2),
                ..SettingsPatch::default()
            },
        ] {
            assert!(sets_own_lane(&patch), "{patch:?}");
        }
    }

    /// A live-only coordinator takes its lane from the patch, not from a settings file another
    /// part of the process has loaded. Fails when the store is read for it.
    #[test]
    fn a_live_only_coordinator_does_not_read_the_settings_store() {
        let loaded = || Some(CoordinatorSettings::default());
        assert!(saved_for(SettingsSink::LiveOnly, loaded).is_none());
        assert!(saved_for(SettingsSink::Saved, loaded).is_some());
    }

    /// The next request finds no own lane.
    #[test]
    fn switching_the_own_lane_off_while_idle_removes_it_for_the_next_request() {
        let coordinator = coordinator(Some(lane(2, ComputeMode::OnlyCpu)));
        assert!(coordinator.own().is_some());
        let off = SettingsPatch {
            render_enabled: Some(false),
            ..SettingsPatch::default()
        };
        assert!(apply(&coordinator, &off, || None, never_acquire));
        assert!(coordinator.own().is_none());
        assert!(
            !apply(&coordinator, &off, || None, never_acquire),
            "the same patch again changes nothing"
        );
    }

    /// A job takes the lane it runs on when it starts. Switching the own lane off while
    /// it runs leaves that job its lane (threads and engines as they were), and the next job
    /// finds none.
    #[test]
    fn a_running_job_keeps_the_own_lane_it_took_when_the_lane_is_switched_off() {
        let coordinator = coordinator(Some(lane(2, ComputeMode::OnlyCpu)));
        let running = coordinator
            .own()
            .expect("the lane is on when the job starts");
        let off = SettingsPatch {
            render_enabled: Some(false),
            render_threads: Some(5),
            ..SettingsPatch::default()
        };
        assert!(apply(&coordinator, &off, || None, never_acquire));

        assert_eq!(
            (running.threads, running.compute_mode),
            (2, ComputeMode::OnlyCpu),
            "the running job keeps its lane as it took it"
        );
        assert!(coordinator.own().is_none(), "the next job has no own lane");
        assert!(!coordinator.own_slot().state().enabled);
    }

    /// A new thread count is what the next trace asks the process-wide permit pool for
    /// (the pool itself is the machine's core count and clamps a larger ask).
    #[test]
    fn a_new_thread_count_is_what_the_next_trace_asks_the_permit_pool_for() {
        let coordinator = coordinator(Some(lane(2, ComputeMode::OnlyCpu)));
        let asked = |coordinator: &Coordinator| {
            let own = coordinator.own().expect("the lane is on");
            crate::render_core::wanted_threads(own.threads)
        };
        assert_eq!(asked(&coordinator), 2);
        let threads = SettingsPatch {
            render_threads: Some(6),
            ..SettingsPatch::default()
        };
        assert!(apply(&coordinator, &threads, || None, never_acquire));
        assert_eq!(
            asked(&coordinator),
            6,
            "the next trace asks for the new count"
        );
    }

    /// A thread count, a mode and the switch together; the lane keeps what the patch
    /// did not set.
    #[test]
    fn a_patch_changes_the_threads_and_the_mode_and_keeps_the_rest() {
        let coordinator = coordinator(Some(lane(2, ComputeMode::OnlyCpu)));
        let threads = SettingsPatch {
            render_threads: Some(6),
            ..SettingsPatch::default()
        };
        assert!(apply(&coordinator, &threads, || None, never_acquire));
        let own = coordinator.own().expect("the lane is still on");
        assert_eq!((own.threads, own.compute_mode), (6, ComputeMode::OnlyCpu));

        let mode = SettingsPatch {
            render_mode: Some(RenderMode::CpuOnly),
            ..SettingsPatch::default()
        };
        assert!(
            !apply(&coordinator, &mode, || None, never_acquire),
            "CPU only was the mode already"
        );
        let own = coordinator.own().expect("the lane is still on");
        assert_eq!(own.threads, 6, "the thread count survives a mode patch");
    }

    /// A mode change reaches the running lane. Fails when the patch's mode is not
    /// applied until a restart.
    #[test]
    fn a_mode_change_reaches_the_running_lane() {
        let coordinator = coordinator(Some(lane(2, ComputeMode::OnlyCpu)));
        let hybrid = SettingsPatch {
            render_mode: Some(RenderMode::GpuAndCpu),
            ..SettingsPatch::default()
        };
        assert!(apply(
            &coordinator,
            &hybrid,
            || None,
            || Arc::new(GpuBackend::disabled())
        ));
        let own = coordinator.own().expect("the lane is still on");
        assert_eq!(own.compute_mode, ComputeMode::Hybrid);
    }

    /// With saved settings the lane follows them, whatever the patch names.
    #[test]
    fn the_saved_settings_decide_the_lane() {
        let coordinator = coordinator(None);
        assert!(coordinator.own().is_none());
        let saved = CoordinatorSettings {
            wizard: WizardSwitches {
                render: true,
                ..WizardSwitches::default()
            },
            render_threads: 3,
            render_mode: RenderChoice::Cpu,
            ..CoordinatorSettings::default()
        };
        let patch = SettingsPatch {
            render_enabled: Some(true),
            ..SettingsPatch::default()
        };
        assert!(apply(
            &coordinator,
            &patch,
            || Some(saved.clone()),
            never_acquire
        ));
        let own = coordinator.own().expect("the lane is on");
        assert_eq!((own.threads, own.compute_mode), (3, ComputeMode::OnlyCpu));
    }

    /// A GPU is acquired only for a lane that is on and needs one.
    #[test]
    fn a_gpu_is_acquired_only_for_a_lane_that_is_on_and_needs_one() {
        let none = Arc::new(GpuBackend::disabled());
        let calls = Cell::new(0_u32);
        let acquire = || {
            calls.set(calls.get() + 1);
            Arc::new(GpuBackend::disabled())
        };
        let _ = gpu_for(true, ComputeMode::OnlyCpu, &none, acquire);
        let _ = gpu_for(false, ComputeMode::Hybrid, &none, acquire);
        assert_eq!(calls.get(), 0, "CPU only, or a lane that is off");
        let acquired = gpu_for(true, ComputeMode::Hybrid, &none, acquire);
        assert_eq!(calls.get(), 1, "a lane that is on with a GPU mode");
        assert!(!Arc::ptr_eq(&acquired, &none));
    }

    /// The GPU backend is acquired when the mode changes to one that uses it, and not
    /// again for a thread count.
    #[test]
    fn the_gpu_is_acquired_on_a_mode_change_and_not_for_a_thread_count() {
        let coordinator = coordinator(Some(lane(2, ComputeMode::OnlyCpu)));
        let calls = Cell::new(0_u32);
        let acquire = || {
            calls.set(calls.get() + 1);
            Arc::new(GpuBackend::disabled())
        };
        let hybrid = SettingsPatch {
            render_mode: Some(RenderMode::GpuAndCpu),
            ..SettingsPatch::default()
        };
        assert!(apply(&coordinator, &hybrid, || None, acquire));
        assert_eq!(calls.get(), 1);
        let threads = SettingsPatch {
            render_threads: Some(4),
            ..SettingsPatch::default()
        };
        assert!(apply(&coordinator, &threads, || None, acquire));
        assert_eq!(calls.get(), 1, "a thread count needs no GPU");
    }

    /// Once the own lane took the saved values, the settings leave the list of
    /// those that wait for a restart, and the status shows the lane as it is.
    #[test]
    fn an_applied_own_lane_leaves_the_list_of_settings_that_wait_for_a_restart() {
        let started = CoordinatorSettings::default();
        let args = started
            .serve_args(Path::new("data"))
            .expect("the defaults make serve arguments");
        let mut info = ServeInfo::new(&args, PathBuf::from("library.sqlite"), false, false);
        info.running.discovery_requested = started.security.discovery;
        let saved = CoordinatorSettings {
            wizard: WizardSwitches {
                render: true,
                ..WizardSwitches::default()
            },
            render_mode: RenderChoice::Cpu,
            render_threads: 3,
            ..started
        };
        let waiting = differing(&saved, &info, None, None);
        assert_eq!(
            waiting,
            vec![
                SettingField::RenderEnabled,
                SettingField::RenderMode,
                SettingField::RenderThreads
            ],
            "before the lane is switched, all three wait"
        );

        let coordinator = coordinator(None);
        let patch = SettingsPatch {
            render_enabled: Some(true),
            ..SettingsPatch::default()
        };
        assert!(apply(
            &coordinator,
            &patch,
            || Some(saved.clone()),
            never_acquire
        ));
        let live = overlay(&info, &coordinator.own_slot().state());
        assert!(live.render && live.threads == 3);
        assert_eq!(live.compute_mode, ComputeMode::OnlyCpu);
        assert_eq!(
            differing(&saved, &live, None, None),
            Vec::<SettingField>::new(),
            "applied live, nothing waits for a restart"
        );
        assert!(
            !info.render,
            "the facts serve started with are not rewritten"
        );
    }

    /// The status of a running coordinator follows the own lane: its row, its card and
    /// its thread count change with the switch, no restart in between.
    #[test]
    fn the_status_of_a_running_coordinator_follows_the_own_lane() {
        let fixture = ServerFixture::coordinator_with("own-lane-status", FAST_LIVENESS, |args| {
            args.render = true;
            args.compute_mode = ComputeMode::OnlyCpu;
            args.threads = 2;
        });
        let coordinator = fixture
            .coordinator
            .as_ref()
            .expect("a coordinator with a worker port");
        let on = status(&fixture);
        assert!(on.own_render.enabled);
        assert_eq!(on.own_render.threads, Some(2));
        assert!(on.render_computers.iter().any(|row| row.own_lane));

        let threads = SettingsPatch {
            render_threads: Some(3),
            ..SettingsPatch::default()
        };
        assert!(apply(coordinator, &threads, || None, never_acquire));
        assert_eq!(status(&fixture).own_render.threads, Some(3));

        let off = SettingsPatch {
            render_enabled: Some(false),
            ..SettingsPatch::default()
        };
        assert!(apply(coordinator, &off, || None, never_acquire));
        let after = status(&fixture);
        assert!(!after.own_render.enabled);
        assert!(!after.render_computers.iter().any(|row| row.own_lane));
        assert_eq!(after.capacity.max_width, 0, "an off lane adds no capacity");
    }
}
