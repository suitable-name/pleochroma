//! Tests of the raw text view: generating, parsing, merging and diffing.
//!
//! The shared fixture lives here; the tests are grouped by what they exercise.

use super::*;
use crate::loading::design_from_asc_text;
use pleochroma_cut_core::{
    ScheduleState,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

mod applying;
mod applying_rows;
mod cheater;
mod concave;
mod finishes;
mod gear;
mod identity;
mod line_diff;
mod parsing;
mod picks;
mod stale;
mod target;

/// Five tiers on a 96-tooth gear: a table, two crown tiers (the second with a stated
/// instruction), a pavilion main and a culet, all pinned to their file masts. Line 6 of
/// the text it generates is the table, line 10 the culet.
const FIXTURE: &str = "GemCad 5.0\n\
        g 96 0.0\n\
        y 4 y\n\
        I 1.54\n\
        H Test stone\n\
        a 0 0.32 n Table\n\
        a 34.5 0.59 0 24 48 72 n C1\n\
        a 41 0.67 12 36 60 84 n C2 G Cut to TCP\n\
        a -41 0.67 0 24 48 72 n P1\n\
        a -0 -0.88 n Culet\n\
        F Hand cut only\n";

fn fixture() -> Design {
    design_from_asc_text("test.asc", FIXTURE, None)
        .expect("the fixture parses")
        .design
}

fn text_of(design: &Design) -> String {
    let solved = design.solve().expect("every tier is pinned");
    generate_text(design, &solved, &[]).expect("the design writes")
}

fn groove() -> ConcaveTier {
    ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -40.0,
        indices: vec![0.0, 24.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.0, 0.1],
        diameter_ratio: 0.5,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    }
}

fn names(state: &ScheduleState) -> Vec<&str> {
    state.tiers.iter().map(|tier| tier.name.as_str()).collect()
}

fn any_line(lines: &[String], needle: &str) -> bool {
    lines.iter().any(|line| line.contains(needle))
}
