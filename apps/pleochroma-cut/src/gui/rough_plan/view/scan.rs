//! The scan in the planner's window: the card, the import report, the layers drawn for it,
//! the camera turn of a finding's Show, and the hover tooltip.
//!
//! The report and the geometry come from `pleochroma_cut_core::rough_plan::mesh_io`, which reads the file on its worker thread;
//! a rough from a saved plan gets its report from the scan thread. The view's state (`state`)
//! keeps them for every scan read this session, and the rough decides which one this module
//! pushes into the window; a refused file is told beside it. A snapshot goes to the render
//! thread, which draws the layers into every finished frame of the rough view. The layers are
//! the repaired triangles, the places where the mesh crosses itself and the outline the grid
//! uses. They are in the rough's frame at the size of the import; Fit to Weight scales the
//! rough about its origin, so they follow by one factor.

mod state;

pub(super) use self::state::ScanState;
pub(super) use super::scan_overlay::OUTLINE_COLOUR;
use super::scan_overlay::key_colors;
use super::{request_render, scene::WorldFrame, showing_result, workers};
use crate::{
    RoughFinding, RoughPlanModel,
    gui::rough_plan::{
        format::to_i32,
        host::{Host, on_host, on_idle_host},
        mesh_task,
    },
};
use glam::{DVec3, Vec3};
use pleochroma_cut_core::rough_plan::{
    RoughBase,
    mesh_io::{
        ImportReport, LEVEL_OK, LEVEL_PROBLEM, LEVEL_REPAIRED, MeshUnit, ReadProgress, ScanLayers,
    },
    shape::hull,
};
use pleochroma_editor::rough_planner::{
    scan_reports::{ScanRecord, switches_of},
    texts::group_thousands,
};
use pleochroma_solid::preview::CameraPose;
use slint::{ComponentHandle, ModelRc, SharedString, TimerMode, VecModel};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// How often the progress of a read is looked at.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);

/// The position of `unit` in the window's unit box.
#[must_use]
pub(in crate::gui::rough_plan) fn unit_position(unit: MeshUnit) -> i32 {
    MeshUnit::ALL
        .iter()
        .position(|&u| u == unit)
        .map_or(0, to_i32)
}

/// "48,212 triangles · 1 cavity"; cavities are told only when there are some, and nothing is
/// said of a rough with no triangles to count.
#[must_use]
fn stats_text(triangles: usize, cavities: usize) -> String {
    if triangles == 0 {
        return String::new();
    }
    let mut text = format!(
        "{} triangle{}",
        group_thousands(triangles),
        if triangles == 1 { "" } else { "s" }
    );
    if cavities > 0 {
        let _ = write!(
            text,
            " \u{b7} {cavities} cavit{}",
            if cavities == 1 { "y" } else { "ies" }
        );
    }
    text
}

/// "30.1 × 58.7 × 21.4 mm", the bounding box.
#[must_use]
fn size_text(extents: [f64; 3]) -> String {
    format!(
        "{:.1} \u{d7} {:.1} \u{d7} {:.1} mm",
        extents[0], extents[1], extents[2]
    )
}

/// The file name of `path`, as the card shows it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}

/// Registers the callbacks of the scan card.
pub(super) fn wire(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    let [repaired, crossing, outline] = key_colors();
    model.set_scan_repaired_color(repaired);
    model.set_scan_crossing_color(crossing);
    model.set_scan_outline_color(outline);
    model.on_finding_show(|index| on_host(|host| finding_show(host, index)));
    model.on_rescan_units(|unit| {
        on_idle_host(move |host| crate::gui::rough_plan::obj_import::rescan(host, unit));
    });
    model.on_dismiss_scan_refusal(|| {
        on_host(|host| {
            host.session.borrow_mut().view.scan.dismiss();
            sync(host);
        });
    });
}

/// A scan was imported: its report and layers are kept for it, with the file and the unit.
///
/// The card and the view follow once the scan is the rough ([`sync`]).
pub(in crate::gui::rough_plan) fn scan_installed(
    host: &Host,
    path: PathBuf,
    unit: MeshUnit,
    report: ImportReport,
    layers: ScanLayers,
) {
    let mut session = host.session.borrow_mut();
    let scan = &mut session.view.scan;
    scan.timer.stop();
    scan.install(path, unit, report, layers);
}

/// A file was refused: a block of its own says so, with the reason, and keeps the file so that
/// another unit can be tried. The rough and the reports are not changed.
pub(in crate::gui::rough_plan) fn scan_refused(
    host: &Host,
    path: PathBuf,
    unit: MeshUnit,
    message: &str,
) {
    {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let scan = &mut session.view.scan;
        scan.timer.stop();
        scan.refuse(
            path,
            unit,
            message.to_owned(),
            session.history.model.clone(),
        );
    }
    sync(host);
}

/// A read started: the triangles it has counted are looked at every moment until the mesh job is
/// over, and shown as the card's progress.
pub(in crate::gui::rough_plan) fn scan_read_started(host: &Host, progress: Arc<ReadProgress>) {
    host.window
        .global::<RoughPlanModel>()
        .set_scan_progress(-1.0);
    {
        let mut session = host.session.borrow_mut();
        let scan = &mut session.view.scan;
        scan.progress = Some(progress);
        scan.timer
            .start(TimerMode::Repeated, PROGRESS_INTERVAL, || {
                on_host(poll_progress);
            });
    }
    push_state(host);
}

/// Tells the window whether a scan file is being read, whether the scan card is shown and
/// whether there is a file to read again.
fn push_state(host: &Host) {
    // Asked first, because it borrows the session itself; and asked at all, because a read that
    // was given up keeps its progress until the timer looks again.
    let busy = mesh_task::is_busy(host);
    let (reading, shown, can_reread) = {
        let session = host.session.borrow();
        let scan = &session.view.scan;
        let base = session.history.model.base;
        let reading = busy && scan.is_reading();
        (
            reading,
            scan.card_shown(&base, reading),
            scan.file(&base).is_some(),
        )
    };
    let model = host.window.global::<RoughPlanModel>();
    model.set_scan_reading(reading);
    model.set_scan_card_shown(shown);
    model.set_scan_can_reread(can_reread);
}

/// Shows how far the read is, or stops looking when no mesh job runs any more.
fn poll_progress(host: &Rc<Host>) {
    let busy = mesh_task::is_busy(host);
    let fraction = host
        .session
        .borrow()
        .view
        .scan
        .progress
        .as_ref()
        .and_then(|progress| progress.fraction());
    if !busy {
        let mut session = host.session.borrow_mut();
        session.view.scan.timer.stop();
        session.view.scan.progress = None;
    }
    push_state(host);
    host.window
        .global::<RoughPlanModel>()
        .set_scan_progress(if busy { fraction.unwrap_or(-1.0) } else { -1.0 });
}

/// The weight check of the window as one more finding, when it says something.
fn weight_finding(model: &RoughPlanModel<'_>) -> Option<RoughFinding> {
    let text = model.get_weight_check_text();
    if text.is_empty() {
        return None;
    }
    let level = match model.get_weight_check_level() {
        1 => LEVEL_OK,
        2 => LEVEL_REPAIRED,
        3 => LEVEL_PROBLEM,
        _ => return None,
    };
    Some(RoughFinding {
        level,
        text,
        detail: model.get_model_text(),
        has_place: false,
    })
}

/// Pushes the scan card's fields into the window: the refused file, then the file, the figures,
/// the verdict and the findings (the weight check last) of the record of the rough.
pub(in crate::gui::rough_plan) fn scan_push(host: &Host) {
    push_state(host);
    let model = host.window.global::<RoughPlanModel>();
    let (refused_file, refused_text, shown) = {
        let session = host.session.borrow();
        let scan = &session.view.scan;
        let base = session.history.model.base;
        let (refused_file, refused_text) = scan
            .refusal()
            .map_or_default(|(path, reason)| (file_name(path), reason.to_owned()));
        let shown = scan.record_of(&base).map(|record| {
            let report = &record.report;
            (
                record.file.as_deref().map_or_default(file_name),
                stats_text(report.triangles, report.cavities),
                size_text(base.bounding_box_extents()),
                report.verdict.index(),
                report.verdict_text.clone(),
                report.findings.clone(),
            )
        });
        (refused_file, refused_text, shown)
    };
    model.set_scan_refusal_file(refused_file.into());
    model.set_scan_refusal_text(refused_text.into());
    let Some((file, stats, size, verdict, verdict_text, findings)) = shown else {
        model.set_scan_file(SharedString::default());
        model.set_scan_stats(SharedString::default());
        model.set_scan_size_text(SharedString::default());
        model.set_scan_verdict(-1);
        model.set_scan_verdict_text(SharedString::default());
        model.set_scan_findings(ModelRc::new(VecModel::from(Vec::<RoughFinding>::new())));
        return;
    };
    let mut rows: Vec<RoughFinding> = findings
        .into_iter()
        .map(|finding| RoughFinding {
            level: finding.level,
            text: finding.text.into(),
            detail: finding.detail.into(),
            has_place: finding.place.is_some(),
        })
        .collect();
    rows.extend(weight_finding(&model));
    model.set_scan_file(file.into());
    model.set_scan_stats(stats.into());
    model.set_scan_size_text(size.into());
    model.set_scan_verdict(verdict);
    model.set_scan_verdict_text(verdict_text.into());
    model.set_scan_findings(ModelRc::new(VecModel::from(rows)));
}

/// The rough, or what is known of its scan, changed: the card follows.
///
/// The rough decides which record is shown, found by the scan identity the registry gives every
/// hull derived from a scan (Fit to Weight, inclusion edits), not by proportional bounds. A scan
/// without a record (a saved plan was opened) gets a report that says it came from a saved plan.
/// A refused file's block stays until Dismiss, a successful import or a change of the rough.
/// The layer switches are set when another scan is shown, the unit box when another file is.
pub(super) fn sync(host: &Host) {
    let (followed, (problems, outline), unit, base) = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let base = session.history.model.base;
        let scan = &mut session.view.scan;
        let followed = scan.follow(&session.history.model);
        (
            followed,
            switches_of(scan.record_of(&base)),
            scan.unit_shown(&base),
            base,
        )
    };
    let model = host.window.global::<RoughPlanModel>();
    if followed.scan {
        model.set_show_problems(problems);
        model.set_show_outline(outline);
    }
    if followed.file
        && let Some(unit) = unit
    {
        model.set_mesh_unit_index(unit_position(unit));
    }
    if let RoughBase::Hull { id, .. } = base {
        request_report(host, base, id);
    }
    scan_push(host);
}

/// The saved-plan report and the layers of hull `id` in `base`.
///
/// The hull's mesh (built again from its recipe when no one holds it) gives the triangle and
/// cavity counts. Runs on the scan thread, never on the event loop.
#[must_use]
pub(super) fn saved_report(base: RoughBase, id: u64) -> (ImportReport, ScanLayers) {
    let mesh = hull::mesh(id);
    let planes = base.to_halfspaces(false).map_or(0, |planes| planes.len());
    let (triangles, cavities) = mesh.as_ref().map_or((0, 0), |mesh| {
        (
            mesh.triangles().len(),
            pleochroma_cut_core::rough_plan::mesh_io::count_cavities(
                mesh.vertices(),
                mesh.triangles(),
            ),
        )
    });
    (
        ImportReport::saved(mesh.is_some(), planes, triangles, cavities),
        ScanLayers::outline_only(&base),
    )
}

/// Asks the scan thread for the saved-plan report of `base`, when there is something to ask.
///
/// The answer is taken by [`report_ready`].
fn request_report(host: &Host, base: RoughBase, id: u64) {
    let mut session = host.session.borrow_mut();
    let Some(ticket) = session.view.scan.ask_report(&base) else {
        return;
    };
    let submitted = session.view.runtime.as_ref().is_some_and(|runtime| {
        runtime
            .scans
            .submit(workers::ScanBuild { ticket, base, id })
            .is_ok()
    });
    if !submitted {
        session.view.scan.report_failed(ticket);
    }
}

/// The scan thread built the saved-plan report for build `ticket`.
///
/// It is kept for its scan whatever the rough is now, and the card follows.
pub(super) fn report_ready(host: &Host, ticket: u64, report: ImportReport, layers: ScanLayers) {
    host.session.borrow_mut().view.scan.report_arrived(
        ticket,
        ScanRecord {
            file: None,
            unit: MeshUnit::Millimetre,
            report,
            layers: Arc::new(layers),
        },
    );
    sync(host);
}

/// The scan thread panicked on saved-plan report `ticket`: the wait
/// for that report ends so a later sync asks for the hull's report again.
pub(super) fn report_failed(host: &Host, ticket: u64) {
    host.session.borrow_mut().view.scan.report_failed(ticket);
}

/// The camera pose that looks at the centre from the side of `direction` (a direction from the
/// centre of the scene), keeping the distance and the roll.
#[must_use]
fn pose_toward(pose: CameraPose, direction: Vec3) -> CameraPose {
    let length = direction.length();
    if length.is_nan() || length < 1e-6 {
        return pose;
    }
    let unit = direction / length;
    CameraPose {
        yaw: unit.x.atan2(unit.z),
        pitch: unit.y.clamp(-1.0, 1.0).asin(),
        ..pose
    }
}

/// Show on finding `index`: the rough is shown (not a result), the Problems layer is on, and the
/// camera turns to the finding's place, which gets a ring.
fn finding_show(host: &Rc<Host>, index: i32) {
    let found = {
        let session = host.session.borrow();
        let base = session.history.model.base;
        session.view.scan.record_of(&base).and_then(|record| {
            let row = usize::try_from(index).ok()?;
            let place = record.report.findings.get(row)?.place?;
            let factor = record.layers.scale_for(&base).unwrap_or(1.0);
            Some((place, record.layers.scan, factor))
        })
    };
    let Some((place, scan, factor)) = found else {
        return;
    };
    if showing_result(host) {
        super::deselect_result(host);
    }
    host.window
        .global::<RoughPlanModel>()
        .set_show_problems(true);
    {
        let mut session = host.session.borrow_mut();
        let base = session.history.model.base;
        let at = DVec3::from_array(place);
        session.view.scan.focus = Some((scan, at));
        let world = WorldFrame::for_base(&base).point(at * factor);
        session.view.pose = pose_toward(session.view.pose, world.as_vec3());
    }
    request_render(host);
}

#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod identity_tests;

#[cfg(test)]
mod tests {
    use super::{identity_tests::deeper_notch, *};
    use crate::{
        MainWindow,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
            obj_import::{C_SHAPE_OBJ, mesh_base_of, scan_from_file},
        },
        harness_support::refuse_next_thread,
    };
    use pleochroma_cut_core::rough_plan::mesh_io::ScanImport;
    use pleochroma_cut_ui_units::on_ui_thread;

    #[test]
    fn the_stats_line_counts_triangles_and_names_cavities_only_when_there_are_some() {
        assert_eq!(stats_text(48_212, 1), "48,212 triangles \u{b7} 1 cavity");
        assert_eq!(stats_text(12, 0), "12 triangles");
        assert_eq!(stats_text(5, 2), "5 triangles \u{b7} 2 cavities");
        assert_eq!(stats_text(1, 0), "1 triangle");
        assert_eq!(
            stats_text(0, 0),
            "",
            "a rough with no triangles says nothing"
        );
    }

    #[test]
    fn the_size_line_is_the_bounding_box_in_millimetres() {
        assert_eq!(
            size_text([30.12, 58.7, 21.4]),
            "30.1 \u{d7} 58.7 \u{d7} 21.4 mm"
        );
    }

    #[test]
    fn the_unit_position_is_the_place_in_the_unit_box() {
        assert_eq!(unit_position(MeshUnit::Millimetre), 0);
        assert_eq!(unit_position(MeshUnit::Inch), 3);
        for unit in MeshUnit::ALL {
            assert_eq!(MeshUnit::from_index(unit_position(unit)), unit);
        }
    }

    #[test]
    fn the_camera_turns_to_the_side_a_place_is_on() {
        let pose = CameraPose {
            yaw: 0.6,
            pitch: 0.45,
            roll: 0.0,
            pan: [0.0, 0.0],
            distance: 3.0,
        };
        let front = pose_toward(pose, Vec3::new(0.0, 0.0, 2.0));
        assert!(front.yaw.abs() < 1e-6 && front.pitch.abs() < 1e-6);
        assert!((front.distance - 3.0).abs() < 1e-9, "the distance is kept");
        let right = pose_toward(pose, Vec3::X);
        assert!((right.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let top = pose_toward(pose, Vec3::Y);
        assert!((top.pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let centre = pose_toward(pose, Vec3::ZERO);
        assert_eq!((centre.yaw, centre.pitch), (pose.yaw, pose.pitch));
    }

    /// A planner whose window is built but not shown, and its host.
    fn bench() -> (MainWindow, Rc<Host>) {
        host_for_test(&memory_db())
    }

    /// Makes `base` the rough, as the landing of an edit does, and follows it.
    fn make_rough(host: &Host, base: RoughBase) {
        host.session.borrow_mut().history.model.base = base;
        sync(host);
    }

    fn scan_of_c_shape() -> ScanImport {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("first.obj");
        std::fs::write(&path, C_SHAPE_OBJ).expect("written");
        scan_from_file(&path, MeshUnit::Millimetre, &ReadProgress::default())
            .expect("the scan imports")
    }

    #[test]
    fn the_card_shows_the_scan_and_the_refusal_beside_each_other() {
        on_ui_thread(|| {
            let (_main, host) = bench();
            let model = host.window.global::<RoughPlanModel>();
            let scan = scan_of_c_shape();
            scan_installed(
                &host,
                "first.obj".into(),
                MeshUnit::Millimetre,
                scan.report.clone(),
                scan.layers.clone(),
            );
            make_rough(&host, scan.base);
            let shown = |model: &RoughPlanModel<'_>| {
                (
                    model.get_scan_file().to_string(),
                    model.get_scan_verdict(),
                    model.get_scan_stats().starts_with("28 triangles"),
                )
            };
            let first = ("first.obj".to_owned(), 0, true);
            assert_eq!(shown(&model), first);
            assert_eq!(model.get_scan_refusal_text(), "");
            model.set_show_outline(true);

            scan_refused(
                &host,
                "b.obj".into(),
                MeshUnit::Inch,
                "The file is too large.",
            );
            assert_eq!(shown(&model), first);
            assert_eq!(model.get_scan_refusal_file(), "b.obj");
            assert_eq!(model.get_scan_refusal_text(), "The file is too large.");
            assert_eq!(model.get_mesh_unit_index(), 3);
            assert!(model.get_show_outline());

            model.invoke_dismiss_scan_refusal();
            assert_eq!(model.get_scan_refusal_file(), "");
            assert_eq!(model.get_scan_refusal_text(), "");
            assert_eq!(model.get_mesh_unit_index(), 0);
            assert_eq!(model.get_scan_file(), "first.obj");
            assert!(model.get_show_outline());

            check_show_of_a_finding(&host, &scan);

            make_rough(
                &host,
                RoughBase::Block {
                    x_mm: 10.0,
                    y_mm: 8.0,
                    z_mm: 6.0,
                },
            );
            assert_eq!(model.get_scan_verdict(), -1);
            assert_eq!(model.get_scan_file(), "");
            assert!(!model.get_show_problems() && !model.get_show_outline());
            close_planner_window();
        });
    }

    #[test]
    fn a_report_thread_that_cannot_start_ends_the_wait() {
        on_ui_thread(|| {
            let (_main, host) = bench();
            let fault = refuse_next_thread("rough-view-scan");
            make_rough(&host, mesh_base_of(C_SHAPE_OBJ));
            assert!(fault.reached());
            assert!(host.session.borrow().view.scan.pending.is_none());
            sync(&host);
            assert!(host.session.borrow().view.scan.pending.is_some());
            close_planner_window();
        });
    }

    /// Show on a finding with a place turns to it; a row without one, or no row, changes nothing.
    fn check_show_of_a_finding(host: &Host, scan: &ScanImport) {
        let model = host.window.global::<RoughPlanModel>();
        let mut report = scan.report.clone();
        let without_place = ImportReport::saved(false, 6, 0, 0).findings.remove(0);
        let mut placed = without_place.clone();
        placed.place = Some([1.0, 2.0, 3.0]);
        report.findings.insert(0, without_place);
        report.findings.insert(0, placed);
        scan_installed(
            host,
            "first.obj".into(),
            MeshUnit::Millimetre,
            report,
            scan.layers.clone(),
        );
        make_rough(host, scan.base);
        let expected = Some((scan.layers.scan, DVec3::new(1.0, 2.0, 3.0)));
        model.invoke_finding_show(0);
        assert_eq!(host.session.borrow().view.scan.focus, expected);
        assert!(model.get_show_problems());
        model.invoke_finding_show(1);
        model.invoke_finding_show(99);
        model.invoke_finding_show(-1);
        assert_eq!(host.session.borrow().view.scan.focus, expected);
    }

    #[test]
    fn a_late_report_fills_the_card_when_the_rough_comes_back() {
        on_ui_thread(|| {
            let (_main, host) = bench();
            let model = host.window.global::<RoughPlanModel>();
            let first = mesh_base_of(C_SHAPE_OBJ);
            let second = mesh_base_of(&deeper_notch());
            make_rough(&host, first);
            let ticket = host
                .session
                .borrow()
                .view
                .scan
                .pending
                .map(|(ticket, _)| ticket)
                .expect("asked for");
            host.session.borrow_mut().history.model.base = second;
            let RoughBase::Hull { id, .. } = first else {
                panic!("a mesh rough");
            };
            let (report, layers) = saved_report(first, id);
            report_ready(&host, ticket, report, layers);
            assert_eq!(model.get_scan_verdict(), -1, "the other rough's report is asked for");
            make_rough(&host, first);
            assert_eq!(model.get_scan_verdict(), 0);
            assert!(model.get_scan_stats().starts_with("28 triangles"));
            close_planner_window();
        });
    }
}
