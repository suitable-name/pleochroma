//! Concave tool settings on the cutting page and in the exported sheets.

use super::{
    Design, SheetDetails, SheetMaterials, TierRef, cutting_sheet_html, turned_square_design,
};
use crate::{
    cut_sheet::{cutting_sheet_pdf, cutting_sheet_text_with, pdf::test_reader::all_texts},
    cutting_mode::{
        CuttingPlan, CuttingStep, build_plan,
        display::StepPage,
        progress::{Progress, StepState},
    },
};

fn square_with_offsets() -> Design {
    let mut design = turned_square_design();
    assert_eq!(design.concave_tiers.len(), 2);
    // Fill the fixture's zeros so every component distinguishes the two scales.
    design.concave_tiers[0].displacement[0] = -0.04;
    design.concave_tiers[1].displacement = [0.06, -0.05, 0.02];
    design
}

fn tool_step(plan: &CuttingPlan, index: usize) -> &CuttingStep {
    plan.steps
        .iter()
        .find(|step| step.tier == TierRef::Concave(index))
        .expect("a step for each tool")
}

fn tool_outputs<'a>(plan: &CuttingPlan, html: &'a str, index: usize) -> (String, &'a str) {
    let step = tool_step(plan, index);
    let page = StepPage::new(&plan.steps, step.number - 1, &Progress::default())
        .expect("the tool step opens");
    let prefix = format!("<tr><td>{}</td>", step.code);
    let row = html
        .split_once("<table class=\"masts\">")
        .expect("mast table")
        .1
        .lines()
        .find(|line| line.starts_with(&prefix))
        .expect("the same tier in the mast table");
    (page.tool, row)
}

#[test]
fn turned_square_tool_dimensions_match_the_measured_axis_in_cutting_mode_and_html() {
    let design = square_with_offsets();
    let solved = design.solve().expect("the square solves");
    let metrics = design
        .measure_from_solved_geom(&solved)
        .expect("resolves")
        .expect("closed stone");
    assert!(metrics.width_caliper / metrics.width_axis < 0.75);
    let specified = design.girdle_diameter_mm.expect("specified girdle width");
    let axis_mm = metrics.width_axis * specified / metrics.width_caliper;
    let plan = build_plan(&design, &solved, &[]).expect("cutting plan");
    let html =
        cutting_sheet_html(&design, &solved, None, SheetMaterials::default()).expect("HTML sheet");
    assert!(html.contains("<th>Tool (mm)</th>"));

    for (index, tier) in design.concave_tiers.iter().enumerate() {
        let [dx, dy, dz] = tier.displacement;
        let ratios = [dx, dy, dz, tier.diameter_ratio];
        for ratio in ratios {
            assert_ne!(
                format!("{:.2}", ratio * axis_mm),
                format!("{:.2}", ratio * specified),
                "the old conversion must be visibly wrong for {ratio}"
            );
        }
        let [x, y, z, diameter] = ratios.map(|ratio| ratio * axis_mm);
        let offsets = format!("({x:.2}, {y:.2}, {z:.2} mm)");
        let (tool, row) = tool_outputs(&plan, &html, index);
        let expected = format!("{offsets}, tool diameter {diameter:.2} mm");
        assert!(tool.ends_with(&expected), "expected {expected} in {tool}");
        let cell = format!("<td>{offsets} (D = {diameter:.2} mm)</td></tr>");
        assert!(row.ends_with(&cell), "expected {cell} in {row}");
    }
}

#[test]
fn missing_or_invalid_width_keeps_tool_ratios_without_millimetres() {
    let mut design = square_with_offsets();
    for width in [None, Some(0.0)] {
        design.girdle_diameter_mm = width;
        let solved = design.solve().expect("the square solves");
        let plan = build_plan(&design, &solved, &[]).expect("cutting plan");
        let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
            .expect("HTML sheet");
        if width.is_none() {
            assert!(!html.contains("<th>Tool (mm)</th>"));
        }
        for (index, tier) in design.concave_tiers.iter().enumerate() {
            let (tool, row) = tool_outputs(&plan, &html, index);
            let [_, _, displacement, details] = tier.second_line_fields();
            for field in [displacement, details] {
                assert!(tool.contains(&field), "missing {field} in {tool}");
                assert!(html.contains(&field), "missing {field} in HTML");
            }
            assert!(!tool.contains("mm"), "{tool}");
            assert!(!row.contains("mm"), "{row}");
        }
    }
}

/// PDF and plain text print the tool ratios only. Read back the published values
/// independently of the sheet formatter, including the PDF's embedded font.
#[test]
fn pdf_and_text_keep_the_authored_tool_ratios_on_the_turned_square() {
    let mut design = square_with_offsets();
    for width in [Some(6.5), None] {
        design.girdle_diameter_mm = width;
        let solved = design.solve().expect("the square solves");
        let pdf =
            cutting_sheet_pdf(&design, &solved, SheetMaterials::default()).expect("PDF sheet");
        let decoded = all_texts(&pdf.bytes).join(" ");
        let text = cutting_sheet_text_with(
            &design,
            &solved,
            SheetMaterials::default(),
            &SheetDetails::default(),
        )
        .expect("text sheet");
        for tier in &design.concave_tiers {
            let [x, y, z] = tier.displacement;
            let fields = [
                format!("X = {x:.3}"),
                format!("Y = {y:.3}"),
                format!("Z = {z:.3}"),
                format!("D/W = {:.3}", tier.diameter_ratio),
            ];
            for field in fields {
                assert!(decoded.contains(&field), "missing {field} in PDF");
                assert!(text.contains(&field), "missing {field} in text");
            }
        }
    }
}

#[test]
fn changing_axis_width_at_fixed_girdle_width_reopens_tool_marks_and_ticks() {
    let mut design = square_with_offsets();
    let plan = |design: &Design| {
        let solved = design.solve().expect("the square solves");
        build_plan(design, &solved, &[]).expect("cutting plan")
    };
    let original = plan(&design);
    let mut progress = Progress::default();
    progress.apply(&progress.mark_done(tool_step(&original, 0)));
    progress.apply(&progress.toggle_chip(tool_step(&original, 1), 0));

    design.concave_tiers[0].name.push_str(" renamed");
    let same = plan(&design);
    assert_eq!(progress.state(tool_step(&same, 0)), StepState::Done);
    assert!(progress.chip_ticked(tool_step(&same, 1), 0));

    // Turn the square onto its sides by changing only the flat tiers. Neither
    // the gear nor any authored tool setting nor the specified width changes.
    for tier in &mut design.tiers {
        tier.indices = vec![2.0, 6.0, 10.0, 14.0];
    }
    let aligned = plan(&design);
    for index in 0..2 {
        let before = tool_step(&same, index);
        let after = tool_step(&aligned, index);
        assert_eq!(before.key, after.key);
        assert_eq!(before.indices, after.indices);
        assert_ne!(before.tool_line, after.tool_line);
    }
    assert_eq!(progress.state(tool_step(&aligned, 0)), StepState::Changed);
    assert!(!progress.chip_ticked(tool_step(&aligned, 1), 0));
}

fn plan_at_axis_width(design: &mut Design, axis_mm: f64, width_token: &str) -> CuttingPlan {
    // Require a successful carve for each edit. Widths still refer to the flat outline.
    let solved = design.solve().expect("the square solves");
    let metrics = design
        .measure_from_solved_geom(&solved)
        .expect("resolves")
        .expect("closed stone");
    let specified = axis_mm * metrics.width_caliper / metrics.width_axis;
    design.girdle_diameter_mm = Some(specified);
    let measured = metrics.width_axis * specified / metrics.width_caliper;
    assert_eq!(format!("{measured:.4}"), width_token);
    build_plan(design, &solved, &[]).expect("cutting plan")
}

fn assert_dimple_reopens(lower: &CuttingPlan, upper: &CuttingPlan) {
    let before = tool_step(lower, 1);
    let after = tool_step(upper, 1);
    assert_eq!(before.key, after.key);
    let mut progress = Progress::default();
    progress.apply(&progress.mark_done(before));
    for (step, diameter) in [(before, "1.02"), (after, "1.03")] {
        let tool = step.tool_line.as_deref().expect("Dimple tool line");
        assert!(
            tool.ends_with(&format!("tool diameter {diameter} mm")),
            "{tool}"
        );
    }
    assert_eq!(progress.state(before), StepState::Done);
    assert_eq!(progress.state(after), StepState::Changed);
}

#[test]
fn a_tool_diameter_crossing_a_hundredth_reopens_even_at_the_same_rounded_width() {
    let mut design = square_with_offsets();
    // With D/W = 0.1 these widths straddle a diameter of 1.025 mm.
    let lower = plan_at_axis_width(&mut design, 10.249_99, "10.2500");
    let upper = plan_at_axis_width(&mut design, 10.250_01, "10.2500");
    assert_dimple_reopens(&lower, &upper);
}

#[test]
fn a_tool_diameter_crossing_a_hundredth_reopens_even_at_the_same_rounded_ratio() {
    let mut design = square_with_offsets();
    // At 10 mm the diameters straddle 1.025 mm even though the persisted
    // six-decimal ratio and four-decimal width are identical.
    let [lower, upper] = [0.102_499_99, 0.102_500_01].map(|ratio| {
        assert_eq!(format!("{ratio:.6}"), "0.102500");
        design.concave_tiers[1].diameter_ratio = ratio;
        plan_at_axis_width(&mut design, 10.0, "10.0000")
    });
    assert_dimple_reopens(&lower, &upper);
}
