//! Where the Angle Sweep dialog draws its parts: the table's columns on a wide window, and
//! everything within reach on a phone.

use pleochroma_web::{
    SweepModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{protocol::FromWorker, solve::SolveResponse};
use slint::{ComponentHandle, Model};

use crate::{
    sweep::{held_answer, pavilion_form, run_one, waiting_sweep},
    sweep_refine::{answer_grid, run_five_by_three},
};

const PHONE: (u32, u32) = (390, 844);
/// The left and right edge of the dialog's card on a [`PHONE`]: 48 px narrower than the
/// window, in its middle.
const CARD: (f32, f32) = (24.0, 366.0);
/// The height of a line switch of the chart, which tells it from the table's heading.
const PILL_HEIGHT: f32 = 22.0;

type Rect = (f32, f32, f32, f32);

/// Runs the One Tier sweep and answers it with a remark of a different length on every row:
/// none on the first, a longer one on each next.
fn run_with_remarks(page: &Page) {
    page.click("Run Sweep");
    page.wait_ms(100);
    let (worker, _, _) = waiting_sweep(page);
    let reply = held_answer(page, worker);
    let Some(FromWorker::SolveResult {
        job_id,
        response,
        elapsed_ms,
    }) = reply.message()
    else {
        panic!("the Worker answers with a result");
    };
    let SolveResponse::AngleSwept(mut data) = *response else {
        panic!("the result is a sweep");
    };
    for (nth, row) in data.rows.iter_mut().enumerate() {
        row.notes = (nth > 0)
            .then(|| "A long remark about this angle. ".repeat(nth * 3))
            .into_iter()
            .collect();
    }
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(SolveResponse::AngleSwept(data)),
            elapsed_ms,
        },
    );
    page.wait_ms(300);
}

/// The box of the table row of `angle`.
fn row_box(page: &Page, angle: &str) -> Rect {
    let start = format!("Angle {angle}");
    let label = page
        .labels()
        .into_iter()
        .find(|label| {
            label.strip_prefix(&start).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(", ") || rest.starts_with(". ")
            })
        })
        .unwrap_or_else(|| panic!("no row of {angle}"));
    page.rects_of(&label)[0]
}

/// The table's heading `title`: the lowest element of that name above the first row (the
/// chart's switches and legend stand higher).
fn heading(page: &Page, title: &str, first_row: Rect) -> Rect {
    page.rects_of(title)
        .into_iter()
        .filter(|rect| rect.1 + rect.3 <= first_row.1 + 0.5)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or_else(|| panic!("no heading {title:?}"))
}

/// Fails when a column's width follows the texts of its own line: rows with remarks of other
/// lengths then put their figures beside their neighbors' and beside the heading.
#[test]
fn every_figure_stands_under_its_heading_whatever_the_remarks() {
    Browser::new().page(|page| {
        page.resize(1600, 1400);
        pavilion_form(page);
        run_with_remarks(page);
        let model = page.ui().global::<SweepModel>();
        let titles: Vec<String> = model
            .get_columns()
            .iter()
            .map(|column| column.title.to_string())
            .collect();
        let rows: Vec<_> = model.get_rows().iter().take(3).collect();
        assert_eq!(rows.len(), 3);
        let first_row = row_box(page, rows[0].angle.as_str());
        for row in &rows {
            let line = row_box(page, row.angle.as_str());
            for (title, cell) in titles.iter().zip(row.cells.iter()) {
                let head = heading(page, title, first_row);
                let right = head.0 + head.2;
                let edges: Vec<f32> = page
                    .rects_of(cell.text.as_str())
                    .into_iter()
                    .filter(|rect| {
                        let middle = rect.1 + rect.3 / 2.0;
                        middle > line.1 && middle < line.1 + line.3
                    })
                    .map(|rect| rect.0 + rect.2)
                    .collect();
                assert!(
                    edges.iter().any(|edge| (edge - right).abs() < 1.0),
                    "{title:?} ends at {right}, its figure {:?} of {} at {edges:?}",
                    cell.text,
                    row.angle
                );
            }
        }
    });
}

/// Scrolls to each control of `labels` and checks that it lies between the card's edges.
fn assert_within_reach(page: &Page, labels: &[&str]) {
    for label in labels {
        page.scroll_into_view(label);
        let rects = page.rects_of(label);
        assert!(!rects.is_empty(), "{label:?} cannot be reached");
        for (x, _, width, _) in rects {
            assert!(
                x >= CARD.0 - 0.5 && x + width <= CARD.1 + 0.5,
                "{label:?} runs out of the dialog: from {x}, {width} wide"
            );
        }
    }
}

/// The header's close button is named by its tooltip.
const CLOSE_BUTTON: &str =
    "Close the angle sweep. A sweep that is running is stopped. Escape does the same.";

/// Fails when a part of One Tier stands beside another and leaves the card of a phone.
#[test]
fn a_phone_reaches_every_control_of_one_tier() {
    Browser::new().page(|page| {
        pavilion_form(page);
        run_one(page);
        page.resize(PHONE.0, PHONE.1);
        page.wait_ms(400);
        let use_label = page.ui().global::<SweepModel>().get_use_label();
        assert_within_reach(
            page,
            &[
                "One Tier",
                "Two Tiers",
                CLOSE_BUTTON,
                "Tier to Sweep",
                "From (degrees)",
                "To (degrees)",
                "Step (degrees)",
                "Run Sweep",
                "Also Average the Tilt Performance (Slower)",
                "Angle on the Chart",
                use_label.as_str(),
                "Copy CSV",
                "Save CSV...",
                "Close",
            ],
        );
        page.scroll_into_view("Angle on the Chart");
        let columns = page.ui().global::<SweepModel>().get_columns();
        for column in columns.iter() {
            let switches: Vec<Rect> = page
                .rects_of(column.title.as_str())
                .into_iter()
                .filter(|rect| (rect.3 - PILL_HEIGHT).abs() < 0.5)
                .collect();
            assert!(!switches.is_empty(), "no switch {:?}", column.title);
            for (x, _, width, _) in switches {
                assert!(
                    x >= CARD.0 - 0.5 && x + width <= CARD.1 + 0.5,
                    "the switch {:?} runs out of the dialog: from {x}, {width} wide",
                    column.title
                );
            }
        }
    });
}

/// Fails when a part of Two Tiers leaves the card of a phone, or the figure choice beside the
/// map squeezes it.
#[test]
fn a_phone_reaches_every_control_of_two_tiers_and_keeps_the_map_wide() {
    Browser::new().page(|page| {
        run_five_by_three(page);
        answer_grid(page);
        page.resize(PHONE.0, PHONE.1);
        page.wait_ms(400);
        assert_within_reach(
            page,
            &[
                "One Tier",
                "Two Tiers",
                CLOSE_BUTTON,
                "Across Tier to Sweep",
                "Down Tier to Sweep",
                "From (degrees)",
                "To (degrees)",
                "Step (degrees)",
                "Run",
                "Also Average the Tilt Performance (Slower)",
                "Figure on the Heat Map",
                "Outline the Best Cells",
                "Use These Angles",
                "Refine Around This",
                "Copy CSV",
                "Save CSV...",
                "Close",
            ],
        );
        page.scroll_into_view("Angle Pair on the Heat Map");
        let (x, _, width, _) = page.rect_of_id("SweepHeatmap::map");
        assert!(width >= 200.0, "the map is {width} px wide");
        assert!(x >= CARD.0 - 0.5 && x + width <= CARD.1 + 0.5);
    });
}
