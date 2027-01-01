//! The `worker` build's start-up: the own lane, the worker port, the coordinator and the job
//! service.

use super::{
    ConnectionLimiter, WorkerSide, accept, access_glue::start_enrollment, addresses::derived_addr,
    lifecycle, live_render, stream_hub, tls,
};
use crate::{
    cli::{ComputeMode, ServeArgs},
    control::{api::ControlState, events::EventHub, table::ConnectionTable},
    coordinator,
};
use pleochroma_net::admin::status::CoordinatorEvent;
use std::{net::SocketAddr, sync::Arc};

/// Makes the worker registry tell the activity feed when a render computer joins or leaves,
/// whoever caused it: the computer itself, a liveness timeout or an administrator.
pub(super) fn publish_worker_events(registry: &coordinator::Registry, hub: &EventHub) {
    use crate::{control::status::worker_display_name, coordinator::WorkerEvent};
    use pleochroma_net::admin::status::WorkerId;

    let hub = hub.clone();
    registry.set_observer(move |event| {
        let published = match event {
            WorkerEvent::Joined(info) => CoordinatorEvent::WorkerJoined {
                id: WorkerId(info.worker_id),
                name: worker_display_name(info),
            },
            WorkerEvent::Left(info) => CoordinatorEvent::WorkerLeft {
                id: WorkerId(info.worker_id),
                name: worker_display_name(info),
            },
        };
        hub.publish(&published);
    });
}

/// Makes the job service tell the activity feed when a job is submitted, starts, or ends, so
/// the feed shows what the coordinator does on its own and not only what an administrator
/// does.
pub(super) fn publish_job_events(jobs: &crate::jobs::JobService, control: &ControlState) {
    use crate::{
        control::jobs::{owner_display, state_of},
        jobs::JobChange,
    };
    use pleochroma_net::admin::status::JobId as StatusJobId;

    let control = control.clone();
    jobs.set_observer(move |owner, info, change| {
        let (owner_name, _) = owner_display(owner, &control.device_names());
        let id = StatusJobId(info.job_id);
        let event = match change {
            JobChange::Submitted => CoordinatorEvent::JobSubmitted {
                id,
                owner: owner_name,
                label: info.label.clone(),
            },
            JobChange::Changed => CoordinatorEvent::JobStateChanged {
                id,
                state: state_of(info.phase),
                owner: owner_name,
                label: info.label.clone(),
            },
        };
        control.hub().publish(&event);
    });
}

/// `worker` builds: acquires the own lane's GPU (only for `--render`), and -- unless
/// `--no-workers` or `--insecure-no-tls` -- opens the worker port with its own limiter,
/// the registry and its liveness thread, plus the worker enrollment listener.
pub(super) fn start_worker_side(
    args: &ServeArgs,
    bind_addr: SocketAddr,
    transport: &tls::Transport,
    liveness: coordinator::LivenessConfig,
    db_path: &std::path::Path,
    lifecycle: &mut lifecycle::Lifecycle,
    table: &ConnectionTable,
) -> Result<(WorkerSide, accept::RenderSetup), String> {
    use pleochroma::renderer::gpu_backend::GpuBackend;
    // Acquired once. A device lost later is re-acquired by the backend itself (cool-down
    // and hourly attempt budget in `pleochroma::renderer::gpu_backend`), and each
    // connection's `WELCOME` reads the backend's state when it is built
    // (`local_render_capability`), so nothing here re-acquires.
    let gpu = Arc::new(
        if args.render && args.compute_mode != ComputeMode::OnlyCpu {
            GpuBackend::acquire()
        } else {
            GpuBackend::disabled()
        },
    );
    let batch = stream_hub::BatchSetup::build(&gpu, args.compute_mode, args.render);

    let mut side = WorkerSide::default();
    match transport {
        tls::Transport::Insecure => tracing::warn!(
            "pleochroma-worker serve: --insecure-no-tls -- no worker port (joining workers always need mutual TLS \
             and a worker certificate)"
        ),
        tls::Transport::Tls { .. } => {
            if args.no_workers() {
                tracing::info!(
                    "pleochroma-worker serve: --no-workers -- the worker port is closed (Accept render computers opens it)"
                );
            }
            // Recorded with the access switches, which open it when render computers are
            // accepted (now, or later while the coordinator runs).
            open_worker_port(
                args, bind_addr, transport, liveness, &mut side, lifecycle, table,
            )?;
        }
    }
    let own_lane = coordinator::OwnLaneSetup {
        gpu: Arc::clone(&gpu),
        threads: args.threads,
        compute_mode: args.compute_mode,
    };
    let own = args.render.then(|| own_lane.clone());
    // HDR maps: the own lane renders HDR scenes from this cache (also a lane that is switched
    // on later), and a coordinator with a worker port holds every HDR job's map through it to
    // forward it to joined workers -- see `crate::assets` for its location and cap.
    let assets = crate::assets::open_configured(args.asset_cache_dir.as_deref(), db_path);
    let coordinator = coordinator::Coordinator::new(
        side.registry.clone(),
        own,
        args.interactive_workers,
        u64::from(args.max_job_memory_mib) * 1024 * 1024,
    )
    .with_interactive_pin(args.pin_interactive_worker.clone())
    .with_small_pictures(
        args.whole_image_secs,
        args.whole_image_pixel_samples,
        args.jobs_per_viewer,
    )
    .with_assets(assets.clone())
    // The own lane can be switched on while the coordinator runs, so its router exists
    // although the lane is off now.
    .with_switchable_own_lane(own_lane)
    .with_batches(&batch)?;
    lifecycle.set_router(coordinator.batches().cloned());
    // The job service, the GPU stream hub, the calibration and the warm-up of the own lane: made
    // now when the lane is on, else at the first switch-on (see `live_render`).
    let live = live_render::LiveRender::new(
        db_path.to_path_buf(),
        assets.clone(),
        Arc::clone(coordinator.own_slot()),
        Arc::clone(&batch),
        // The `PREPARING` counts of the computers joined to this coordinator (none without a
        // worker port).
        side.registry
            .as_ref()
            .map_or_else(Arc::default, |registry| {
                Arc::clone(registry.preparing_counts())
            }),
    );
    if args.render {
        live.lane_changed(true);
    }
    if let Some(pin) = coordinator.interactive_pin() {
        tracing::info!(
            "pleochroma-worker serve: live-view requests that take joined workers use worker {:?} \
             first while it is available (--pin-interactive-worker)",
            pin.label()
        );
    }
    let coordinator = Arc::new(coordinator);
    side.coordinator = Some(Arc::clone(&coordinator));
    let render = accept::RenderSetup {
        registry: side.registry.clone(),
        coordinator,
        assets,
        live,
        payload: args.payload_encoding,
        batch,
    };
    Ok((side, render))
}

/// `worker` builds: opens the worker port with its own limiter, the registry with its
/// liveness thread, and the worker enrollment listener, recording them in `side`.
fn open_worker_port(
    args: &ServeArgs,
    bind_addr: SocketAddr,
    transport: &tls::Transport,
    liveness: coordinator::LivenessConfig,
    side: &mut WorkerSide,
    lifecycle: &lifecycle::Lifecycle,
    table: &ConnectionTable,
) -> Result<(), String> {
    let tls::Transport::Tls {
        config,
        certificate,
        auth: viewer_auth,
    } = transport
    else {
        return Ok(()); // no worker port without TLS
    };
    let worker_bind = derived_addr(
        args.worker_bind(),
        bind_addr,
        crate::cli::WORKER_PORT_OFFSET,
        "--worker-bind",
        args.allow_remote,
    )?;
    // The same certificate switch as the viewer port: one change reaches both.
    let auth = tls::worker_auth(args, viewer_auth.trust_switch())?;
    let registry = coordinator::Registry::new(liveness);
    coordinator::Registry::spawn_liveness(&registry);
    lifecycle.access().install_port(
        worker_listener_config(
            args,
            worker_bind,
            (Arc::clone(config), auth.clone()),
            Arc::clone(&registry),
            table.clone(),
        ),
        Arc::clone(&registry),
        table.clone(),
    );
    // Derived from the CONFIGURED worker address (an ephemeral port 0 stays 0).
    side.enroll_registry = start_enrollment(
        args,
        args.worker_enroll_bind(),
        worker_bind,
        1,
        (Some(&auth), Some(certificate)),
        lifecycle.access(),
        None,
    )?;
    side.auth = Some(auth);
    side.registry = Some(registry);
    Ok(())
}

/// What the worker port needs, from the `serve` arguments: its own `--max-connections` cap and the
/// pre-authentication gate built from the same settings as every other port's.
pub(super) fn worker_listener_config(
    args: &ServeArgs,
    bind_addr: SocketAddr,
    (tls_config, auth): (Arc<rustls::ServerConfig>, tls::Auth),
    registry: Arc<coordinator::Registry>,
    table: ConnectionTable,
) -> coordinator::WorkerListenerConfig {
    coordinator::WorkerListenerConfig {
        bind_addr,
        tls_config,
        auth,
        limiter: ConnectionLimiter::new(args.max_connections),
        pre_auth: super::PreAuthGate::from_args(args),
        max_connections: args.max_connections,
        registry,
        table,
    }
}

/// The start-up probe scene (the one in `render_core::hybrid`, shared with `join`).
pub(super) fn probe_scene() -> pleochroma_net::SceneState {
    crate::render_core::hybrid::probe_scene()
}

/// One-line capability summary for the startup log line, matching what `WELCOME`
/// advertises before any worker joins.
pub(super) fn capability_summary(args: &ServeArgs) -> String {
    if !args.render {
        return "library + coordinator for joined workers; no own render lane (add --render to render here)"
            .to_string();
    }
    match args.compute_mode {
        ComputeMode::OnlyCpu => "library + render (CPU only, --only-cpu)".to_string(),
        ComputeMode::OnlyGpu => "library + render (GPU only, --only-gpu)".to_string(),
        ComputeMode::Hybrid => "library + render (--render)".to_string(),
    }
}
