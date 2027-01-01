//! What the window is told about the scan card: whether it is shown, whether a file is read and
//! whether there is one to read again.

use super::key_colors;
use crate::{
    MainWindow, RoughPlanModel,
    gui::rough_plan::{
        editing,
        editor_link::tests::memory_db,
        host::{Host, close_planner_window, host_for_test},
        mesh_task::{self, BUSY_MESSAGE, JobEnd},
        obj_import::{
            self, C_SHAPE_OBJ, CUBE_OBJ, mesh_base_of, scan_from_file,
        },
        shape_worker,
        test_host::{block, sapphire},
    },
};
use pleochroma_cut_core::rough_plan::mesh_io::{MeshUnit, ReadProgress, ScanImport};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;
use std::{path::PathBuf, rc::Rc};

/// A planner whose window is built but not shown.
fn planner() -> (MainWindow, Rc<Host>) {
    host_for_test(&memory_db())
}

/// A folder with the file `name` holding `text`.
fn file_with(name: &str, text: &str) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join(name);
    std::fs::write(&path, text).expect("written");
    (folder, path)
}

fn read(path: &std::path::Path, unit: MeshUnit) -> ScanImport {
    scan_from_file(path, unit, &ReadProgress::default()).expect("the scan imports")
}

/// The cube of [`CUBE_OBJ`] with its sides of 20 times 0.0017: a file in meters.
fn cube_in_meters() -> String {
    CUBE_OBJ
        .lines()
        .map(|line| {
            line.strip_prefix("v ").map_or_else(
                || line.to_string(),
                |rest| {
                    let scaled: Vec<String> = rest
                        .split_whitespace()
                        .map(|word| {
                            format!("{}", word.parse::<f64>().expect("a number") * 0.0017)
                        })
                        .collect();
                    format!("v {}", scaled.join(" "))
                },
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `(scan_card_shown, scan_reading, base_kind)` of the window.
fn state(host: &Host) -> (bool, bool, i32) {
    let model = host.window.global::<RoughPlanModel>();
    (
        model.get_scan_card_shown(),
        model.get_scan_reading(),
        model.get_base_kind(),
    )
}

#[test]
fn the_first_scan_shows_its_card_while_it_is_read() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        block(&host, ["40", "30", "25"]);
        let (_folder, path) = file_with("cube.obj", CUBE_OBJ);
        obj_import::import_file(&host, path.clone(), MeshUnit::Millimetre);
        assert_eq!(state(&host), (true, true, 0));

        mesh_task::cancel(&host);
        let scan = read(&path, MeshUnit::Millimetre);
        obj_import::land_import(&host, path, MeshUnit::Millimetre, Ok(scan));
        assert_eq!(state(&host), (true, false, 3));
        let model = host.window.global::<RoughPlanModel>();
        assert_eq!(model.get_scan_file(), "cube.obj");
        close_planner_window();
    });
}

#[test]
fn a_first_scan_in_the_wrong_unit_can_be_corrected_on_the_card() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        block(&host, ["40", "30", "25"]);
        let (_folder, path) = file_with("metres.obj", &cube_in_meters());
        let message = scan_from_file(&path, MeshUnit::Millimetre, &ReadProgress::default())
            .expect_err("0.034 mm is refused");
        obj_import::land_import(
            &host,
            path.clone(),
            MeshUnit::Millimetre,
            Err(JobEnd::Failed(message)),
        );
        let model = host.window.global::<RoughPlanModel>();
        assert_eq!(state(&host), (true, false, 0));
        let refusal = model.get_scan_refusal_text().to_string();
        assert!(
            refusal.contains("Choose m in File units on the scan card"),
            "{refusal}"
        );

        model.invoke_rescan_units(2);
        assert_eq!(model.get_mesh_unit_index(), 2);
        assert!(mesh_task::is_busy(&host));
        assert!(model.get_scan_reading());

        mesh_task::cancel(&host);
        let scan = read(&path, MeshUnit::Metre);
        obj_import::land_import(&host, path, MeshUnit::Metre, Ok(scan));
        assert_eq!(model.get_base_kind(), 3);
        let size = model.get_scan_size_text().to_string();
        assert!(size.starts_with("34.0"), "{size}");
        assert_eq!(model.get_scan_refusal_text(), "");
        close_planner_window();
    });
}

#[test]
fn another_mesh_job_or_a_read_given_up_is_not_reading_a_scan() {
    on_ui_thread(|| {
        let (_folder, path) = file_with("cube.obj", CUBE_OBJ);
        let (_main, host) = planner();
        sapphire(&host);
        editing::install_base(&host, mesh_base_of(C_SHAPE_OBJ));
        shape_worker::answer_now(&host);
        let model = host.window.global::<RoughPlanModel>();
        model.set_weighed_ct("50".into());
        model.invoke_fit_to_weight();
        assert!(model.get_mesh_busy());
        assert!(!model.get_scan_reading());
        assert!(model.get_scan_card_shown(), "the rough is a scan");

        obj_import::import_file(&host, path.clone(), MeshUnit::Millimetre);
        assert!(!model.get_scan_reading());
        assert_eq!(model.get_error_text(), BUSY_MESSAGE);
        close_planner_window();

        let (_second_main, second) = planner();
        block(&second, ["40", "30", "25"]);
        obj_import::import_file(&second, path, MeshUnit::Millimetre);
        mesh_task::cancel(&second);
        super::sync(&second);
        let (shown, reading, _) = state(&second);
        assert!(!reading);
        assert!(!shown);
        close_planner_window();
    });
}

#[test]
fn re_read_is_offered_only_for_a_known_file() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        assert!(!model.get_scan_can_reread());

        editing::install_base(&host, mesh_base_of(C_SHAPE_OBJ));
        super::sync(&host);
        assert!(!model.get_scan_can_reread(), "a scan of a saved plan");
        model.invoke_rescan_units(1);
        assert_eq!(
            model.get_error_text(),
            "There is no scan file to read again. Choose Replace Scan to pick one."
        );
        assert_eq!(model.get_mesh_unit_index(), 0);

        let (_folder, path) = file_with("c.obj", C_SHAPE_OBJ);
        let scan = read(&path, MeshUnit::Millimetre);
        obj_import::land_import(&host, path, MeshUnit::Millimetre, Ok(scan));
        assert!(model.get_scan_can_reread());
        close_planner_window();
    });
}

#[test]
fn the_planner_gives_the_window_the_colors_of_the_key() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        sapphire(&host);
        let model = host.window.global::<RoughPlanModel>();
        let [repaired, crossing, outline] = key_colors();
        assert_eq!(model.get_scan_repaired_color(), repaired);
        assert_eq!(model.get_scan_crossing_color(), crossing);
        assert_eq!(model.get_scan_outline_color(), outline);
        close_planner_window();
    });
}
