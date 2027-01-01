//! The rough's history carries its scan, and a save carries its color.
//!
//! Setup only, by callback: the planner is opened (see `planner_setup`). Scans are picked
//! through the 3D Scan tile and the scan menu, Undo and Redo are Ctrl+Z and Ctrl+Y (the
//! header buttons share their labels with the editor's behind the screen).

use std::fmt::Write as _;

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::{
    saved::{
        dto::{PoseChoiceDto, RoughColourDto},
        format::{parse_and_validate_plan, serialize_loaded_plan},
    },
    zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
};
use pleochroma_editor::rough_planner::carat::NO_WEIGHING_MESSAGE;
use pleochroma_web::harness::{Browser, Page};
use pleochroma_web_core::{
    protocol::ToWorker,
    solve::{SolveRequest, rough::RoughJob},
};
use slint::Model;

use crate::planner_setup::{
    UNIT_BOX, answer_until, block, design, export, finish, import, is_plan, open_planner,
    open_saved, planner, posted_plans, press_control, press_plan, run_one, save_as, type_into,
};

/// Fit to Weight without a weight answers, and its line goes with the next input. Fails when
/// the button is off or silent.
#[test]
fn fit_to_weight_without_a_weight_is_answered_in_the_browser() {
    Browser::new().page(|page| {
        open_planner(page);
        press_control(page, "Fit to Weight");
        assert_eq!(planner(page).get_error_text().as_str(), NO_WEIGHING_MESSAGE);

        block(page, "30");
        finish(page);
        press_control(page, "Fit to Weight");
        assert_eq!(planner(page).get_error_text().as_str(), NO_WEIGHING_MESSAGE);

        type_into(page, "Carat (ct)", "50");
        finish(page);
        assert_eq!(planner(page).get_error_text().as_str(), "");
        press_control(page, "Fit to Weight");
        finish(page);
        let text = planner(page).get_model_text();
        assert!(text.contains("50.00 ct"), "{text}");
    });
}

/// A size corrected in its field is planned without Return, by the button and by the key.
#[test]
fn a_corrected_size_is_planned_without_leaving_the_field() {
    for by_key in [false, true] {
        Browser::new().page(|page| {
            import(page, "a.psdd", &design(1, 43.0, false));
            open_planner(page);
            block(page, "30");
            type_into(page, "Rough X (mm)", "abc");

            press_control(page, "Rough X (mm)");
            page.press("Ctrl+A");
            page.type_text("32");
            if by_key {
                page.press("Ctrl+Return");
            } else {
                press_plan(page);
            }
            answer_until(page, |page| !posted_plans(page).is_empty());

            let plans = posted_plans(page);
            assert_eq!(plans.len(), 1, "{by_key}");
            let width = plans[0].job.model.base.bounding_box_extents()[0];
            assert!((width - 32.0).abs() < 1e-9, "{width}");
            assert_eq!(planner(page).get_error_text().as_str(), "", "{by_key}");
        });
    }
}

/// A rough the cuts leave nothing of is refused with its reason until it is corrected.
#[test]
fn an_impossible_rough_is_refused_in_the_browser_until_it_is_corrected() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 43.0, false));
        open_planner(page);
        block(page, "30");
        planner(page).set_open_step(2);
        planner(page).invoke_add_cut(0);
        page.settle();
        type_into(page, "Setback A (mm)", "1000");
        finish(page);

        press_plan(page);
        let why = planner(page).get_error_text();
        assert_ne!(why.as_str(), "");
        assert_eq!(why, planner(page).get_model_error());
        assert_eq!(posted_plans(page).len(), 0);

        type_into(page, "Setback A (mm)", "2");
        finish(page);
        assert_eq!(planner(page).get_error_text().as_str(), "");
        press_plan(page);
        answer_until(page, |page| !posted_plans(page).is_empty());
        assert_eq!(posted_plans(page).len(), 1);
    });
}

/// An OBJ of the triangles `faces` (1-based) over `corners`.
fn obj(corners: &[[f64; 3]], faces: &[[usize; 3]]) -> Vec<u8> {
    let mut text = String::new();
    for [x, y, z] in corners {
        writeln!(text, "v {x} {y} {z}").expect("a String takes every line");
    }
    for [a, b, c] in faces {
        writeln!(text, "f {a} {b} {c}").expect("a String takes every line");
    }
    text.into_bytes()
}

/// An `x` x 10 x 10 box of 12 triangles, without its last one when `holed`.
pub fn box_obj(x: f64, holed: bool) -> Vec<u8> {
    let corners = [
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, 10.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [x, 0.0, 10.0],
        [x, 10.0, 10.0],
        [0.0, 10.0, 10.0],
    ];
    let faces = [
        [1, 4, 3],
        [1, 3, 2],
        [5, 6, 7],
        [5, 7, 8],
        [1, 2, 6],
        [1, 6, 5],
        [4, 8, 7],
        [4, 7, 3],
        [1, 5, 8],
        [1, 8, 4],
        [2, 3, 7],
        [2, 7, 6],
    ];
    obj(&corners, &faces[..faces.len() - usize::from(holed)])
}

/// A wedge in the same 20 x 10 x 10 bounds: 8 triangles.
fn wedge_obj() -> Vec<u8> {
    let corners = [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [20.0, 0.0, 10.0],
        [0.0, 10.0, 10.0],
    ];
    let faces = [
        [1, 3, 2],
        [4, 5, 6],
        [1, 2, 5],
        [1, 5, 4],
        [1, 4, 6],
        [1, 6, 3],
        [2, 3, 6],
        [2, 6, 5],
    ];
    obj(&corners, &faces)
}

/// An L-shaped prism in the 20 x 10 x 10 bounds. It is not its own hull, so the planner keeps
/// its mesh and scales it on the Worker; a convex scan is scaled on the page.
fn notched_obj() -> Vec<u8> {
    let corners = [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [20.0, 5.0, 0.0],
        [10.0, 5.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [20.0, 0.0, 10.0],
        [20.0, 5.0, 10.0],
        [10.0, 5.0, 10.0],
        [10.0, 10.0, 10.0],
        [0.0, 10.0, 10.0],
    ];
    let faces = [
        [1, 3, 2],
        [1, 4, 3],
        [1, 6, 4],
        [4, 6, 5],
        [7, 8, 9],
        [7, 9, 10],
        [7, 10, 12],
        [10, 11, 12],
        [1, 2, 8],
        [1, 8, 7],
        [2, 3, 9],
        [2, 9, 8],
        [3, 4, 10],
        [3, 10, 9],
        [4, 5, 11],
        [4, 11, 10],
        [5, 6, 12],
        [5, 12, 11],
        [6, 1, 7],
        [6, 7, 12],
    ];
    obj(&corners, &faces)
}

/// Picks a mesh file through the scan menu, or the 3D Scan tile when there is no scan yet.
pub fn load_scan(page: &Page, name: &str, bytes: Vec<u8>) {
    page.pick_file(name, bytes);
    if page.has("Scan Menu") {
        press_control(page, "Scan Menu");
        press_control(page, "Replace Scan...");
    } else {
        press_control(page, "3D Scan");
    }
    finish(page);
}

fn undo(page: &Page) {
    page.press("Ctrl+Z");
    finish(page);
}

fn redo(page: &Page) {
    page.press("Ctrl+Y");
    finish(page);
}

/// What the scan card and the view's layers hold.
#[derive(Debug, Clone, PartialEq)]
struct Card {
    file: String,
    stats: String,
    size: String,
    findings: Vec<String>,
    /// The problem and outline overlays.
    layers: (bool, bool),
    can_reread: bool,
}

fn card(page: &Page) -> Card {
    let model = planner(page);
    Card {
        file: model.get_scan_file().to_string(),
        stats: model.get_scan_stats().to_string(),
        size: model.get_scan_size_text().to_string(),
        findings: model
            .get_scan_findings()
            .iter()
            .map(|finding| finding.text.to_string())
            .collect(),
        layers: (model.get_show_problems(), model.get_show_outline()),
        can_reread: model.get_scan_can_reread(),
    }
}

const SMALL: &str = "20.0 \u{d7} 10.0 \u{d7} 10.0 mm";
const LARGE: &str = "200.0 \u{d7} 100.0 \u{d7} 100.0 mm";

/// Picks the next unit in the File units box (millimeters to centimeters).
fn next_unit(page: &Page) {
    press_control(page, UNIT_BOX);
    page.press("Down");
    page.press("Escape");
    finish(page);
}

/// Undo and Redo bring their scan's file, figures, findings,
/// overlays and unit back, and a unit change reads that file once. A page keeping the last
/// file or report shows the wedge's after Undo and reads it again when the unit changes.
#[test]
fn undo_and_redo_bring_their_own_scan_back() {
    Browser::new().page(|page| {
        open_planner(page);
        load_scan(page, "box.obj", box_obj(20.0, true));
        let holed = card(page);
        assert_eq!(
            (holed.file.as_str(), holed.size.as_str()),
            ("box.obj", SMALL)
        );
        assert!(
            holed.layers.0 || holed.layers.1,
            "the hole is shown: {holed:?}"
        );
        load_scan(page, "wedge.obj", wedge_obj());
        let wedge = card(page);
        assert_eq!(wedge.file, "wedge.obj");
        assert_eq!(wedge.layers, (false, false));
        assert_ne!(wedge.findings, holed.findings);

        undo(page);
        assert_eq!(card(page), holed);
        redo(page);
        assert_eq!(card(page), wedge);
        undo(page);

        next_unit(page);
        let large = card(page);
        assert_eq!(
            (large.file.as_str(), large.size.as_str()),
            ("box.obj", LARGE)
        );
        assert_eq!(planner(page).get_mesh_unit_index(), 1);
        undo(page);
        assert_eq!(card(page), holed);
        assert_eq!(planner(page).get_mesh_unit_index(), 0);
        redo(page);
        assert_eq!(card(page), large);
    });
}

/// Picks a file that is no mesh: the refusal's block names it, and the card of the scan in use
/// is the one `before`, apart from what can be read again.
fn refuse_bad_file(page: &Page, before: &Card) {
    load_scan(page, "bad.obj", b"not a mesh".to_vec());
    assert_refused_beside(page, before);
}

fn assert_refused_beside(page: &Page, before: &Card) {
    let shown = Card {
        can_reread: before.can_reread,
        ..card(page)
    };
    assert_eq!(&shown, before);
    assert_eq!(planner(page).get_scan_refusal_file(), "bad.obj");
    assert_ne!(planner(page).get_scan_refusal_text(), "");
}

fn assert_no_refusal(page: &Page) {
    assert_eq!(planner(page).get_scan_refusal_file(), "");
    assert_eq!(planner(page).get_scan_refusal_text(), "");
}

/// A refused file is told beside the report of the scan in use, until Dismiss or a change of
/// the rough. Fails when the refusal takes the report's place or stays after the change.
#[test]
fn a_refused_file_leaves_the_report_of_the_scan_in_use() {
    Browser::new().page(|page| {
        open_planner(page);
        load_scan(page, "box.obj", box_obj(20.0, true));
        let before = card(page);
        let verdict = planner(page).get_scan_verdict();

        refuse_bad_file(page, &before);
        assert_eq!(planner(page).get_scan_verdict(), verdict);
        press_control(page, "Dismiss");
        finish(page);
        assert_no_refusal(page);
        assert_eq!(card(page), before);

        refuse_bad_file(page, &before);
        planner(page).invoke_add_cut(2);
        finish(page);
        assert_no_refusal(page);
        assert_eq!(card(page).file, before.file);
        assert_eq!(card(page).findings.len(), before.findings.len());

        undo(page);
        refuse_bad_file(page, &before);
        next_unit(page);
        assert_refused_beside(page, &before);
        assert_eq!(planner(page).get_mesh_unit_index(), 1, "the refused file was read");
    });
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        load_scan(page, "bad.obj", b"not a mesh".to_vec());
        assert_eq!(planner(page).get_scan_refusal_file(), "bad.obj");
        assert_eq!(planner(page).get_base_kind(), 0);
        assert_eq!(planner(page).get_scan_verdict(), -1);

        type_into(page, "Rough X (mm)", "30");
        finish(page);
        assert_no_refusal(page);
    });
}

/// Re-read is off; the unit box sets the unit for the next file and reads no scan.
fn the_unit_box_reads_no_scan(page: &Page) {
    let before = card(page);
    let unit = planner(page).get_mesh_unit_index();
    press_control(page, "Scan Menu");
    assert_eq!(page.control_enabled("Re-read"), Some(false));
    press_control(page, "Scan Menu");
    press_control(page, UNIT_BOX);
    page.press("Down");
    page.press("Escape");
    finish(page);
    assert_eq!(card(page), before);
    assert_eq!(planner(page).get_mesh_unit_index(), unit + 1);
    assert_eq!(planner(page).get_error_text().as_str(), "");
    assert!(!planner(page).get_running());
}

/// The other half of Undo and Redo: the bytes of the oldest of five scans are let go. Its
/// name, figures and overlay stay right, it cannot be read again, and picking it anew works.
#[test]
fn the_oldest_of_five_scans_keeps_its_card_and_cannot_be_read_again() {
    Browser::new().page(|page| {
        open_planner(page);
        load_scan(page, "first.obj", box_obj(20.0, true));
        let first = card(page);
        assert!(first.can_reread);
        for (name, x) in [
            ("b.obj", 21.0),
            ("c.obj", 22.0),
            ("d.obj", 23.0),
            ("e.obj", 24.0),
        ] {
            load_scan(page, name, box_obj(x, false));
        }
        for _ in 0..4 {
            undo(page);
        }
        let dropped = Card {
            can_reread: false,
            ..first.clone()
        };
        assert_eq!(card(page), dropped);
        the_unit_box_reads_no_scan(page);

        // The unit box set the unit for the next file: the same numbers are centimeters now.
        load_scan(page, "first.obj", box_obj(20.0, true));
        assert_eq!(
            card(page),
            Card {
                size: LARGE.to_owned(),
                ..first
            }
        );
        assert_eq!(planner(page).get_mesh_unit_index(), 1);
    });
}

/// A scan of a saved plan has no file, says so and cannot be read again.
#[test]
fn a_scan_of_a_saved_plan_cannot_be_read_again() {
    let mut browser = Browser::new();
    browser.page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        load_scan(page, "box.obj", box_obj(20.0, false));
        press_plan(page);
        finish(page);
        let _ = save_as(page, "Scanned");
    });
    browser.page(|page| {
        open_planner(page);
        open_saved(page, "Scanned");
        finish(page);
        let shown = card(page);
        assert_eq!((shown.file.as_str(), shown.can_reread), ("", false));
        assert!(planner(page).get_scan_verdict() >= 0, "the scan card is up");
        the_unit_box_reads_no_scan(page);
    });
}

const fn is_fill(message: &ToWorker) -> bool {
    matches!(
        message,
        ToWorker::Solve {
            request: SolveRequest::RoughPlanner(RoughJob::MeasureRough { .. }),
            ..
        }
    )
}

/// Whether a fill job waits at a Worker.
fn fill_waits(page: &Page) -> bool {
    let workers = page.workers();
    let _ = workers.boot();
    workers
        .alive()
        .iter()
        .any(|worker| workers.inbox(worker.id).iter().any(is_fill))
}

/// Lets every solve job finish, one message at a time, and counts the fill jobs on the way.
fn finish_counting_fills(page: &Page) -> usize {
    let mut fills = 0;
    for _ in 0..3 {
        page.wait_ms(400);
        let workers = page.workers();
        loop {
            let _ = workers.boot();
            let mut ran = false;
            for worker in workers.alive() {
                let inbox = workers.inbox(worker.id);
                let Some(next) = inbox.first() else {
                    continue;
                };
                // A cancelled plan leaves a Cancel message behind, which has to be taken
                // too or the Worker never reaches the next job.
                if !matches!(
                    next,
                    ToWorker::SetScene { .. }
                        | ToWorker::TraceChunk { .. }
                        | ToWorker::Picture { .. }
                ) {
                    fills += usize::from(is_fill(next));
                    ran |= workers.run_next(worker.id);
                }
            }
            if !ran {
                break;
            }
        }
    }
    fills
}

/// The "Fill" line of the first design of the first layout.
fn fill_line(page: &Page) -> Option<String> {
    planner(page)
        .get_results()
        .row_data(0)?
        .groups
        .row_data(0)?
        .metrics
        .iter()
        .find(|metric| metric.label == "Fill")
        .map(|metric| metric.value.to_string())
}

fn assert_fill_line(page: &Page) {
    let line = fill_line(page).expect("the Fill line");
    assert!(
        line.ends_with("% of its piece")
            || line.ends_with("% of their pieces")
            || line.ends_with("% of the model"),
        "{line}"
    );
}

/// The fill figures are measured by the Worker, once per list. Fails when the page measures
/// itself (the line is there before any answer), asks again at a press, measures for a
/// saved plan without a job, or takes the answer of a list that is gone.
#[test]
fn the_fill_figure_arrives_once_and_stays() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open_planner(page);
        load_scan(page, "box.obj", box_obj(20.0, false));
        import(page, "a.psdd", &design(1, 41.0, false));
        press_plan(page);
        answer_until(page, |page| !posted_plans(page).is_empty());
        let _ = run_one(page, is_plan);
        assert!(planner(page).get_results().row_count() > 0);
        assert_eq!(fill_line(page), None, "no figure before the answer");
        assert_eq!(finish_counting_fills(page), 1);
        assert_fill_line(page);

        // Starred and taken back, so that Save All keeps its name.
        press_control(page, "Star Layout 1");
        press_control(page, "Star Layout 1");
        planner(page).invoke_stone_action(0, 3, "".into());
        page.settle();
        page.press("Ctrl+Z");
        assert_eq!(finish_counting_fills(page), 0, "no press asks again");
        assert_fill_line(page);
        let _ = save_as(page, "Kept");

        press_plan(page);
        planner(page).invoke_cancel();
        assert_eq!(finish_counting_fills(page), 0, "a cancelled plan asks nothing");
        assert_fill_line(page);
    });
    browser.page(|page| {
        open_planner(page);
        open_saved(page, "Kept");
        page.wait_ms(500);
        answer_until(page, fill_waits);
        assert!(planner(page).get_results().row_count() > 0);
        assert_eq!(fill_line(page), None, "the answer is held back");

        // The plan is opened anew while the answer for the list before is on its way.
        let workers = page.workers();
        let asked = workers
            .alive()
            .iter()
            .find(|worker| workers.inbox(worker.id).iter().any(is_fill))
            .expect("the fill job waits")
            .id;
        let held = workers.compute_next(asked).expect("the job computes");
        open_saved(page, "Kept");
        workers.deliver(held);
        assert_eq!(fill_line(page), None, "that answer is dropped");
        assert_eq!(finish_counting_fills(page), 1);
        assert_fill_line(page);
    });
}

/// The first scan of a rough has its card, its panel in the view and its words on Plan while it
/// is read. Fails when the window waits for the rough to be a scan.
#[test]
fn the_first_scan_shows_its_card_while_it_is_read() {
    let read_box = |page: &Page| {
        open_planner(page);
        block(page, "20");
        page.pick_file("box.obj", box_obj(20.0, false));
        press_control(page, "3D Scan");
        page.settle();
        assert!(planner(page).get_scan_card_shown());
        assert!(planner(page).get_scan_reading());
    };
    Browser::new().page(|page| {
        read_box(page);
        assert!(page.has("Reading the scan..."));
        assert!(page.has("The window stays usable meanwhile."));
        assert!(page.has("waits for the scan"));

        finish(page);
        assert_eq!(planner(page).get_scan_file(), "box.obj");
        assert!(planner(page).get_scan_card_shown());
        assert!(!planner(page).get_scan_reading());
    });
    Browser::new().page(|page| {
        read_box(page);
        page.click("New Rough");
        page.settle();
        assert!(!planner(page).get_scan_card_shown());
        assert!(!planner(page).get_scan_reading());
    });
}

/// Checks the words of a mesh job that reads no scan.
fn assert_waits_for_the_mesh(page: &Page) {
    assert!(planner(page).get_mesh_busy());
    assert!(!planner(page).get_scan_reading());
    assert!(!page.has("Reading the scan..."));
    assert!(page.has(planner(page).get_mesh_busy_text().as_str()));
    assert!(page.has("waits for the mesh"));
}

/// Fit to Weight on a scan and an inclusion on a block are not called reading a scan.
#[test]
fn scaling_a_scan_is_not_called_reading() {
    Browser::new().page(|page| {
        open_planner(page);
        load_scan(page, "notched.obj", notched_obj());
        type_into(page, "Carat (ct)", "50");
        finish(page);
        press_control(page, "Fit to Weight");
        page.settle();
        assert_waits_for_the_mesh(page);
        assert!(planner(page).get_scan_card_shown(), "the rough is a scan");
    });
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        press_control(page, "Add an Inclusion");
        planner(page).set_inclusion_kind_index(1);
        page.settle();
        type_into(page, "Diameter (mm)", "3");
        press_control(page, "Add Inclusion");
        page.settle();
        assert_waits_for_the_mesh(page);
        assert!(!planner(page).get_scan_card_shown());
    });
}

/// The color and the color wizard's choice of a desktop plan are in
/// the copy the browser saves, and the imported file itself stays as it was. A save that
/// drops the sections fails the copy's assertions while the original export still passes.
#[test]
fn a_browser_copy_of_a_desktop_plan_keeps_its_color() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        let _ = save_as(page, "Browser plan");

        // The same plan as the desktop writes it with a color.
        let mut loaded = parse_and_validate_plan(&export(page, "Browser plan"))
            .expect("the browser's plan reads");
        let colour = RoughColourDto {
            version: ZONING_FORMAT_VERSION,
            zoned_json: encode_zoned(&ZonedAbsorption::new(ZoneAbsorption::per_mm(
                AbsorptionTensor::isotropic(vec![AbsorptionBand::new(480.0, 40.0, 0.05)]),
            )))
            .expect("the zones are valid"),
            fit_json: "{\"fit\":true}".to_owned(),
            created: 1_700_000_123,
        };
        loaded.name = "Desktop plan".to_owned();
        loaded.colour = Some(colour.clone());
        loaded.wizard_pose_choices = vec![PoseChoiceDto {
            layout: 0,
            stone: 0,
            pose: 1,
        }];
        let desktop = serialize_loaded_plan(&loaded).expect("the desktop plan writes");

        page.pick_file("desk.psrd", desktop.clone().into_bytes());
        page.click_control("Saved Plans");
        press_control(page, "Import...");
        finish(page);
        assert_eq!(
            export(page, "Desktop plan"),
            desktop,
            "the original is untouched"
        );

        open_saved(page, "Desktop plan");
        finish(page);
        page.click_control("Layouts");
        let _ = save_as(page, "Browser copy");
        let saved = parse_and_validate_plan(&export(page, "Browser copy")).expect("the copy reads");
        assert_eq!(saved.colour, Some(colour));
        assert_eq!(saved.wizard_pose_choices, loaded.wizard_pose_choices);
        assert_eq!(saved.layouts, loaded.layouts);
        assert_eq!(saved.overrides.stones, loaded.overrides.stones);
    });
}
