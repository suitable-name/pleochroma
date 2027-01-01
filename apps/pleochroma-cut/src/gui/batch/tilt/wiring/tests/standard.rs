//! The shipped desktop batch routes under two real viewport lights.

use super::{super::super::engine::lane_tests::library, *};
use crate::{
    ViewportModel,
    gui::{batch::remote_phases::tls_peer::TlsPeer, render::quality::setup_material_and_quality_callbacks},
};
use pleochroma::{
    color::metrics::{FIGURE_MODEL_VERSION, canonical_environment, evaluate_gem_optical_metrics},
    optics::raytracer::{EnvironmentSource, LightingPreset},
};
use pleochroma_net::messages::{
    AxisTiltCurves, TiltCurvesRequest, TiltCurvesResponse, TiltCurvesResult,
};
use pleochroma_vault::model::tilt_curves::{TILT_FIGURE_MODEL, TiltPerformanceCurves};
use std::{f32::consts::FRAC_PI_2, sync::mpsc};

struct Fixture {
    ui: MainWindow,
    db: Mutex<Database>,
    render: Arc<Mutex<RenderContext>>,
    id: i64,
    _folder: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let (db, ids) = library(1);
        let ui = MainWindow::new().expect("the batch window builds");
        let render = Arc::new(Mutex::new(RenderContext::default()));
        let folder = tempfile::tempdir().expect("private settings folder");
        let settings = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        crate::gui::messages::install(&ui);
        setup_material_and_quality_callbacks(&ui, &render, &settings);
        Self { ui, db, render, id: ids[0], _folder: folder }
    }

    fn set_viewport_light(&self, preset: LightingPreset) -> LitView {
        self.ui.global::<ViewportModel>().invoke_lighting_changed(preset.index());
        let view = RenderContext::lock(&self.render);
        assert_eq!(view.lighting_preset, preset, "the wired live light must change");
        LitView {
            pose: (view.yaw, view.pitch),
            environment: view.lighting_preset.studio(view.exposure, view.light_yaw, view.light_pitch)
                .with_head_shadow(view.head_shadow_deg),
        }
    }

    /// The same batch work that the window spawns, with an explicit one-lane delivery choice.
    /// Each run starts with no current curves for this exact catalogue record.
    fn run(&self, peer: Option<&TlsPeer>, stop: &BatchStop) -> DesignReport {
        {
            let library = self.db.lock().expect("vault lock");
            library.delete_tilt_curves(self.id).expect("clear this row's curves");
            let is_empty = library.get_tilt_curves(self.id).expect("read before run").is_none();
            drop(library);
            assert!(is_empty);
        }
        let settings = TiltBatchSettings {
            worker: peer.map(|peer| peer.worker().clone()),
            live_compute_target: if peer.is_some() {
                LiveComputeTarget::RemoteOnly
            } else {
                LiveComputeTarget::LocalOnly
            },
            remote_batch_lanes: 1,
        };
        let weak = self.ui.as_weak();
        let db = &self.db;
        let render = &self.render;
        let entry = self.id;
        thread::scope(|scope| {
            scope.spawn(move || {
                run_tilt_work(&weak, db, render, &settings, vec![entry], stop, JobTicket::for_test(1))
            }).join().expect("the tilt batch thread returns")
        }).expect("the desktop batch starts")
    }

    fn stored(&self) -> Option<TiltPerformanceCurves> {
        self.db.lock().expect("vault lock").get_tilt_curves(self.id).expect("read the stored curves")
    }
}

struct LitView {
    pose: (f32, f32),
    environment: EnvironmentSource<'static>,
}

fn samples(curves: &TiltPerformanceCurves) -> Vec<u32> {
    curves.axes.iter()
        .flat_map(|axis| [&axis.brilliance_pct, &axis.extinction_pct, &axis.windowing_pct])
        .flatten().map(|value| value.to_bits()).collect()
}

fn one_finished(fixture: &Fixture, report: &DesignReport) -> TiltPerformanceCurves {
    assert!(!report.cancelled, "{report:?}");
    assert_eq!(report.design_total, 1, "{report:?}");
    assert_eq!(report.counts, Counts { computed: 1, ..Counts::default() }, "{report:?}");
    fixture.stored().expect("the exact row has freshly stored curves of the current model")
}

/// The recorded request arrives through the TLS handshake before the mock replies. Its reply
/// comes from the measured baseline and uses the real wire encoding. No second worker trace is
/// needed to check the desktop transport and persistence paths.
fn deliver(fixture: &Fixture, curves: &TiltPerformanceCurves) -> (TiltCurvesRequest, TiltPerformanceCurves) {
    let axes = curves.axes;
    let (send, received) = mpsc::sync_channel(1);
    let peer = TlsPeer::start_tilt(move |request| {
        let request_id = request.request_id;
        send.send(request).expect("report the received request");
        Some(TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
            request_id,
            axes: axes.map(|axis| AxisTiltCurves::from_arrays(
                axis.brilliance_pct, axis.extinction_pct, axis.windowing_pct,
            )),
        })))
    });
    let report = fixture.run(Some(&peer), &BatchStop::default());
    let stored = one_finished(fixture, &report);
    let request = received.try_recv().expect("a fresh request reached the peer");
    assert_eq!(peer.received(), ["tilt curves"]);
    (request, stored)
}

fn assert_sensitive_view_and_standard_pole(
    views: [LitView; 2],
    request: &TiltCurvesRequest,
    curves: &TiltPerformanceCurves,
) {
    assert_eq!(views[0].pose, views[1].pose, "leave the actual viewport camera in place");
    let scene = &request.scene;
    assert!(!scene.planes.is_empty() && scene.tools.is_empty() && scene.frosted_planes.is_empty());
    assert_eq!(scene.material.name, "Sapphire");
    let view_brilliance = views.map(|view| {
        let figures = evaluate_gem_optical_metrics(
            &scene.planes, &scene.material, view.pose.0, view.pose.1, view.environment,
        );
        assert!(figures.measured, "the viewport light control must measure the same real stone");
        figures.brilliance_pct.to_bits()
    });
    assert_ne!(view_brilliance[0], view_brilliance[1], "the camera's Brilliance responds to the actual light choice");

    let table = evaluate_gem_optical_metrics(
        &scene.planes, &scene.material, 0.0, FRAC_PI_2, canonical_environment(),
    );
    assert!(table.measured);
    let pole = [table.brilliance_pct, table.extinction_pct, table.windowing_pct].map(f32::to_bits);
    for axis in &curves.axes {
        let found = [axis.brilliance_pct[90], axis.extinction_pct[90], axis.windowing_pct[90]];
        assert_eq!(found.map(f32::to_bits), pole, "the saved reference pole uses the standard");
    }
}

/// A remote-only run really stores the delivered samples. Deliberately change one valid wire
/// sample as a control that would fail if this lane silently computed or recovered locally.
fn remote_reply_is_authoritative(
    fixture: &Fixture, request: &TiltCurvesRequest, baseline: &TiltPerformanceCurves,
) {
    let mut reply = baseline.clone();
    let value = reply.axes[0].brilliance_pct[0];
    reply.axes[0].brilliance_pct[0] = if value < 50.0 { 80.0 } else { 20.0 };
    let expected = samples(&reply);
    let (fresh_request, stored) = deliver(fixture, &reply);
    assert_eq!(&fresh_request, request);
    assert_ne!(expected, samples(baseline));
    assert_eq!(samples(&stored), expected, "the desktop must store the wire result");
}

/// Stop after the desktop request reaches the peer, while it has no reply to store.
fn cancel_remote(fixture: &Fixture, request: &TiltCurvesRequest) {
    let cancel = Arc::new(BatchStop::default());
    let received_cancel = Arc::clone(&cancel);
    let (send, received) = mpsc::sync_channel(1);
    let peer = TlsPeer::start_tilt(move |fresh| {
        send.send(fresh).expect("report the in-flight request");
        received_cancel.cancel();
        None
    });
    let report = fixture.run(Some(&peer), &cancel);
    assert!(report.cancelled, "{report:?}");
    assert_eq!(report.counts, Counts::default(), "{report:?}");
    assert!(fixture.stored().is_none(), "a cancelled remote batch stores nothing");
    assert_eq!(&received.try_recv().expect("cancel came from a real in-flight request"), request);
    assert_eq!(peer.received(), ["tilt curves"]);
}

#[test]
fn both_desktop_tilt_batch_routes_keep_every_standard_sample_when_the_viewport_light_changes() {
    on_ui_thread(|| {
        let fixture = Fixture::new();
        let grading = fixture.set_viewport_light(LightingPreset::Aset);
        let standard = one_finished(&fixture, &fixture.run(None, &BatchStop::default()));
        let expected = samples(&standard);
        assert_eq!(expected.len(), 2172);
        for axis in &standard.axes {
            assert!(axis.brilliance_pct.iter().any(|value| value.to_bits() != axis.brilliance_pct[0].to_bits()),
                    "a placeholder constant must not pass as a measured axis");
        }
        let (first, under_grading) = deliver(&fixture, &standard);
        assert_eq!(samples(&under_grading), expected);

        let tent = fixture.set_viewport_light(LightingPreset::LightTent);
        let local = one_finished(&fixture, &fixture.run(None, &BatchStop::default()));
        assert_eq!(samples(&local), expected);
        let (second, under_tent) = deliver(&fixture, &standard);
        assert_eq!(samples(&under_tent), expected);
        assert_eq!(first, second, "the full wire scene and model stay unchanged");
        assert_eq!(first.model_version, FIGURE_MODEL_VERSION);
        assert_eq!(first.model_version, TILT_FIGURE_MODEL);
        assert_eq!(first.scene.lighting_preset, preview_render::BATCH_TILT_LIGHTING_PRESET);
        assert_sensitive_view_and_standard_pole([grading, tent], &first, &standard);
        remote_reply_is_authoritative(&fixture, &first, &standard);
        cancel_remote(&fixture, &first);
    });
}
