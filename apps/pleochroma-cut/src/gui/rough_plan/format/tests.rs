use super::*;
use crate::gui::rough_plan::metrics::fixtures;
use pleochroma_cut_core::rough_plan::{
    Axis, BarCut, CutOrder, CutPlan, PlacedStone, SlabCut, StonePose,
};
use pleochroma_editor::rough_planner::results::piece_positions;

fn stone(entry_id: i64, carat: f64) -> PlacedStone {
    PlacedStone {
        entry_id,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [5.0; 3],
        stone_size_mm: [4.6; 3],
        table_axis: Axis::Y,
        carat,
        volume_mm3: carat * 20.0,
        pose: StonePose {
            center_mm: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        },
    }
}

/// A layout whose stones sit in one slab and one bar, one 5 mm piece each: the cut plan
/// matches the stones one to one.
fn layout(stones: Vec<PlacedStone>) -> RoughLayout {
    let total: f64 = stones.iter().map(|s| s.carat).sum();
    let cut_plan = CutPlan {
        slabs: vec![SlabCut {
            thickness_mm: 5.0,
            bars: vec![BarCut {
                width_mm: 5.0,
                pieces_mm: vec![5.0; stones.len()],
            }],
        }],
    };
    RoughLayout {
        cut_order: CutOrder::Yxz,
        stones,
        cut_plan,
        total_carat: total,
        total_volume_mm3: total * 20.0,
        yield_fraction: 0.412,
        exact_fit: false,
    }
}

/// Rows of a plan whose design shapes are unknown.
static NO_SHAPES: BTreeMap<i64, DesignShape> = BTreeMap::new();

fn context<'a>(
    titles: &'a BTreeMap<i64, String>,
    statuses: &'a BTreeMap<i64, DesignStatus>,
    settings: &'a PlanSettings,
    designs: &'a DesignData,
) -> RowContext<'a> {
    RowContext {
        titles,
        statuses,
        shapes: &NO_SHAPES,
        settings,
        weighed_ct: Some(9.54),
        model: None,
        rough_extents: Some([10.0, 8.0, 6.0]),
        designs,
    }
}

#[test]
fn the_groups_of_a_layout_carry_their_legend_names() {
    let titles = BTreeMap::from([
        (3, "Emerald Cut 01".to_string()),
        (4, "Emerald Step 02".to_string()),
    ]);
    let (statuses, designs) = (BTreeMap::new(), DesignData::default());
    let settings = PlanSettings::default();
    let layout = layout(vec![
        stone(3, 1.0),
        stone(3, 1.0),
        stone(4, 2.0),
        stone(9, 1.0),
    ]);
    let rows = group_rows(&layout, &context(&titles, &statuses, &settings, &designs));
    let shorts: Vec<&str> = rows.iter().map(|r| r.short_name.as_str()).collect();
    assert_eq!(shorts, ["Emerald Cut", "Emerald Step", "Design #9"]);
}

#[test]
fn a_fresh_plan_has_no_chips_and_every_group_is_linkable() {
    let titles = BTreeMap::from([(3, "Emerald cut".to_string())]);
    let (statuses, designs) = (BTreeMap::new(), DesignData::default());
    let settings = PlanSettings::default();
    let layout = layout(vec![stone(3, 1.0), stone(3, 1.0), stone(4, 2.0)]);
    let rows = group_rows(&layout, &context(&titles, &statuses, &settings, &designs));
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Emerald cut", "Design #4"]);
    assert_eq!(
        rows.iter().map(|r| r.swatch_index).collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(
        rows.iter()
            .all(|r| r.status.is_empty() && r.status_level == 0)
    );
    assert!(rows.iter().all(|r| r.linkable));
    assert_eq!(rows[0].count, 2);
    assert_eq!(rows[0].entry_id, 3);
}

#[test]
fn statuses_become_chips_and_a_deleted_design_is_not_linkable() {
    let titles = BTreeMap::new();
    let statuses = BTreeMap::from([
        (1, DesignStatus::Deleted),
        (2, DesignStatus::Changed),
        (
            3,
            DesignStatus::MatchedByTitle {
                resolved_entry_id: 30,
            },
        ),
        (4, DesignStatus::Unchanged),
    ]);
    let (designs, settings) = (DesignData::default(), PlanSettings::default());
    let layout = layout(vec![
        stone(1, 4.0),
        stone(2, 3.0),
        stone(3, 2.0),
        stone(4, 1.0),
    ]);
    let rows = group_rows(&layout, &context(&titles, &statuses, &settings, &designs));
    let chip = |id: i32| {
        let row = rows.iter().find(|r| r.name.ends_with(&format!("#{id}")));
        row.map(|r| (r.status.clone(), r.status_level, r.linkable, r.entry_id))
    };
    assert_eq!(chip(1), Some(("design deleted".to_string(), 3, false, -1)));
    assert_eq!(
        chip(2),
        Some(("design changed since saved".to_string(), 2, true, 2))
    );
    // A design matched by title links to the entry it resolved to.
    assert_eq!(chip(3), Some(("matched by title".to_string(), 1, true, 30)));
    assert_eq!(chip(4), Some((String::new(), 0, true, 4)));
}

#[test]
fn the_match_chip_belongs_to_the_source_group() {
    let statuses = BTreeMap::from([(
        3,
        DesignStatus::MatchedByTitle {
            resolved_entry_id: 30,
        },
    )]);
    assert_eq!(status_of(&statuses, 3), ("matched by title", 1));
    assert_eq!(status_of(&statuses, 30), ("", 0));
    assert_eq!(effective_id(&statuses, 3), Some(30));
    assert_eq!(effective_id(&statuses, 30), Some(30));
}

#[test]
fn a_row_carries_the_layout_figures_and_the_weighed_yield() {
    let titles = BTreeMap::new();
    let (statuses, designs) = (BTreeMap::new(), DesignData::default());
    let settings = PlanSettings::default();
    let mut ctx = context(&titles, &statuses, &settings, &designs);
    let layout = layout(vec![stone(3, 3.714)]);
    let row = result_row(4, &layout, &ctx);
    assert_eq!(row.rank, 4);
    assert_eq!(row.total_ct, "3.71 ct");
    assert_eq!(row.yield_pct, "41.2 %");
    assert_eq!(row.yield_weight_text, "38.9 % of 9.54 ct weighed");
    assert_eq!(row.saw_text, "0 cuts · kerf loss ≤ 0.00 ct");
    assert_eq!(row.stone_count, 1);
    assert!(row.cut_plan.starts_with(
        "Cut order: slabs across Y, bars across X, pieces across Z (each cut loses 0.30 mm)"
    ));

    ctx.weighed_ct = None;
    assert_eq!(result_row(1, &layout, &ctx).yield_weight_text, "");
    ctx.rough_extents = None;
    assert_eq!(result_row(1, &layout, &ctx).saw_text, "");
}

/// The `(slab, bar, piece, design name)` of every "Piece" line of a plan text, read
/// from the "Slab S" and "  Bar B" headers above it.
fn piece_lines(text: &str) -> Vec<(usize, usize, usize, String)> {
    let number = |rest: &str| {
        rest.split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|digits| digits.parse::<usize>().ok())
            .expect("a number follows the keyword")
    };
    let (mut slab, mut bar) = (0, 0);
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Slab ") {
            slab = number(rest);
        } else if let Some(rest) = line.strip_prefix("  Bar ") {
            bar = number(rest);
        } else if let Some(rest) = line.strip_prefix("    Piece ") {
            let name = rest
                .split_once(": ")
                .and_then(|(_, tail)| tail.split(',').next())
                .expect("a piece line names its design");
            found.push((slab, bar, number(rest), name.to_string()));
        }
    }
    found
}

#[test]
fn an_exact_fit_row_has_no_saw_plan_and_says_where_to_put_the_stone() {
    let fit = fixtures::exact_fit_layout();
    let titles = BTreeMap::new();
    let (statuses, designs) = (BTreeMap::new(), DesignData::default());
    let settings = PlanSettings::default();
    let ctx = context(&titles, &statuses, &settings, &designs);
    let row = result_row(1, &fit, &ctx);
    // Table normal (0.6, 0.8, 0): acos(0.8) = 36.87 degrees from Top, shown as 37;
    // the pose centre is (5, 4, 3) mm.
    assert_eq!(
        row.cut_plan,
        "Exact fit, no saw plan: place the stone as shown in Orientation \
         (table tilted 37° from Top), center 5.00, 4.00, 3.00 mm"
    );
    assert_eq!(row.saw_text, "");
    assert_eq!(row.stone_count, 1);
    for forbidden in ["Cut order", "Slab", "Bar", "Piece"] {
        assert!(!row.cut_plan.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn a_planned_layout_row_lists_one_piece_line_per_stone() {
    // Four 5 mm cubes fill a 10 x 10 x 5 mm block, so the planner returns four
    // stones; a three-stage plan for four pieces needs three cuts whatever the order.
    let layout = fixtures::planned_four_stone_layout();
    let positions = piece_positions(&layout);
    assert_eq!(positions.len(), 4);
    let plan = &layout.cut_plan.slabs;
    for &(slab, bar, piece) in &positions {
        assert!(piece <= plan[slab - 1].bars[bar - 1].pieces_mm.len());
    }
    let titles = BTreeMap::new();
    let (statuses, designs) = (BTreeMap::new(), DesignData::default());
    let settings = PlanSettings {
        kerf_mm: 0.0,
        ..PlanSettings::default()
    };
    let mut ctx = context(&titles, &statuses, &settings, &designs);
    ctx.rough_extents = Some([10.0, 10.0, 5.0]);
    let row = result_row(1, &layout, &ctx);
    assert_eq!(row.stone_count, 4);
    assert_eq!(row.saw_text, "3 cuts · kerf loss ≤ 0.00 ct");
    assert!(row.cut_plan.starts_with("Cut order: slabs across"));
    let lines = piece_lines(&row.cut_plan);
    assert_eq!(lines.len(), 4);
    for ((slab, bar, piece, _), expected) in lines.iter().zip(&positions) {
        assert_eq!((*slab, *bar, *piece), *expected);
    }
}

/// The metric-list checks of a result row that run through the desktop's row builder
/// ([`group_rows`]) with the library's extents and the plan's recorded design shapes.
mod group_metric_rows {
    use crate::gui::rough_plan::{
        format::{DesignData, RowContext, group_rows},
        metrics::{DesignFacts, group_metrics},
        saved::dto::DesignShape,
    };
    use pleochroma_cut_core::rough_plan::{
        Axis, PlacedStone, PlanSettings, RoughLayout, StonePose,
    };
    use pleochroma_vault::model::solid_extents::SolidExtents;
    use std::collections::BTreeMap;

    const UP: [f64; 3] = [0.0, 1.0, 0.0];

    fn extents() -> SolidExtents {
        SolidExtents {
            width_caliper: 1.0,
            length_caliper: 1.5,
            width_axis: 1.0,
            length_axis: 1.5,
            height: 0.7,
            volume: 0.9,
        }
    }

    /// A stone of `volume` mm³ in the piece `origin..origin + size` (its own box is 0.4 mm
    /// smaller, as a sawn stone's is); its carat is a tenth of its volume.
    fn stone(
        scale: f64,
        table_normal: [f64; 3],
        volume: f64,
        origin: [f64; 3],
        size: [f64; 3],
    ) -> PlacedStone {
        PlacedStone {
            entry_id: 1,
            piece_origin_mm: origin,
            piece_size_mm: size,
            stone_size_mm: size.map(|s| s - 0.4),
            table_axis: Axis::Y,
            carat: volume / 10.0,
            volume_mm3: volume,
            pose: StonePose {
                center_mm: [0.0; 3],
                axes: [[1.0, 0.0, 0.0], table_normal, [0.0, 0.0, 1.0]],
                mm_per_unit: scale,
            },
        }
    }

    fn layout(stones: Vec<PlacedStone>) -> RoughLayout {
        let total: f64 = stones.iter().map(|s| s.volume_mm3).sum();
        RoughLayout {
            cut_order: pleochroma_cut_core::rough_plan::CutOrder::Xyz,
            stones,
            cut_plan: pleochroma_cut_core::rough_plan::CutPlan { slabs: Vec::new() },
            total_carat: total / 10.0,
            total_volume_mm3: total,
            yield_fraction: 0.5,
            exact_fit: false,
        }
    }

    fn metric<'a>(metrics: &'a [(String, String)], label: &str) -> Option<&'a str> {
        metrics
            .iter()
            .find(|(name, _)| name == label)
            .map(|(_, value)| value.as_str())
    }

    /// The "Orientation" metric line of `layout`, through the shared metric list.
    fn orientation_line(layout: &RoughLayout) -> String {
        let stones: Vec<&PlacedStone> = layout.stones.iter().collect();
        group_metrics(&stones, layout, None, &DesignFacts::default())
            .into_iter()
            .find(|(label, _)| label == "Orientation")
            .map_or_else(String::new, |(_, value)| value)
    }

    /// The "Size" line of the result row for a one-stone layout (entry id 1, scale 5), built by
    /// `group_rows` with the library's current `extents` and the given planned `shapes`.
    fn row_size_line(shapes: &BTreeMap<i64, DesignShape>, extents: SolidExtents) -> Option<String> {
        let layout = layout(vec![stone(5.0, UP, 10.0, [0.0; 3], [5.0; 3])]);
        let designs = DesignData {
            extents: BTreeMap::from([(1, extents)]),
            ..DesignData::default()
        };
        let (titles, statuses) = (BTreeMap::new(), BTreeMap::new());
        let settings = PlanSettings::default();
        let ctx = RowContext {
            titles: &titles,
            statuses: &statuses,
            shapes,
            settings: &settings,
            weighed_ct: None,
            model: None,
            rough_extents: None,
            designs: &designs,
        };
        let rows = group_rows(&layout, &ctx);
        assert_eq!(rows.len(), 1);
        metric(&rows[0].metrics, "Size").map(str::to_string)
    }

    /// The result row reads the planned shape of the stone's entry id. With a recorded width 1
    /// and ratios 1.5 and 0.7 at stone scale 5 the line is 5 x 1.5 = 7.50, 5 x 1 = 5.00 and
    /// 5 x 0.7 = 3.50 mm, whatever the library holds now; a design now twice as large (width 2,
    /// length 3, height 1.4) only adds the rescaled flag.
    #[test]
    fn the_row_size_comes_from_the_planned_shape_and_flags_a_rescaled_design() {
        let planned = DesignShape {
            fingerprint: [1.5, 0.7, 0.9],
            width_caliper: Some(1.0),
            extents_version: 1,
        };
        let shapes = BTreeMap::from([(1, planned)]);
        let doubled = SolidExtents {
            width_caliper: 2.0,
            length_caliper: 3.0,
            width_axis: 2.0,
            length_axis: 3.0,
            height: 1.4,
            volume: 7.2,
        };
        assert_eq!(
            row_size_line(&shapes, extents()).as_deref(),
            Some("L x W x D = 7.50 x 5.00 x 3.50 mm")
        );
        assert_eq!(
            row_size_line(&shapes, doubled).as_deref(),
            Some("L x W x D = 7.50 x 5.00 x 3.50 mm (design rescaled)")
        );
    }

    /// Without a planned shape (an empty map, or a shape that stored no width) the row follows
    /// the current extents: at scale 5 a width-2, length-3, height-1.4 design gives 15.00 x
    /// 10.00 x 7.00 mm, and there is nothing to call rescaled.
    #[test]
    fn a_missing_planned_shape_leaves_the_row_size_to_the_current_extents() {
        let doubled = SolidExtents {
            width_caliper: 2.0,
            length_caliper: 3.0,
            width_axis: 2.0,
            length_axis: 3.0,
            height: 1.4,
            volume: 7.2,
        };
        let expected = Some("L x W x D = 15.00 x 10.00 x 7.00 mm");
        assert_eq!(
            row_size_line(&BTreeMap::new(), doubled).as_deref(),
            expected
        );
        let without_width = BTreeMap::from([(1, DesignShape::default())]);
        assert_eq!(row_size_line(&without_width, doubled).as_deref(), expected);
    }

    /// The Orientation line is that of the stone in the pose it is cut in (the effective
    /// layout the rows are formatted from), not of the pose the planner first gave it.
    #[test]
    fn the_orientation_line_follows_the_pose_the_stone_is_cut_in() {
        use pleochroma_cut_core::rough_plan::orientation::{PlanSettingsOverrides, StoneChoice};
        let raw = layout(vec![stone(5.0, UP, 10.0, [0.0; 3], [5.0; 3])]);
        let mut planner = PlanSettingsOverrides::default();
        planner.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        let cut = crate::gui::rough_plan::axis::layouts::effective_layout(
            &raw,
            0,
            &planner,
            &BTreeMap::new(),
        );
        assert_eq!(orientation_line(&raw), "table faces Top (+Y)");
        assert_ne!(
            orientation_line(&cut),
            orientation_line(&raw),
            "pose 1 turns the table over"
        );
    }
}
