//! Tests of the shared result presentation: the metric texts, the legend names, the cut
//! plan text and the palette.

use super::*;
use pleochroma_cut_core::rough_plan::{
    BarCut, CandidateDesign, CutOrder, CutPlan, DesignHull, PlanSettings, RoughBlock, RoughLayout,
    SingleFit, SlabCut, StonePose, job::rebuilt_exact_fit, layout_from_single_fit, plan_rough,
};

/// The exact fit of a 2 mm cube (design 7, corners at +-1 model unit, 1 mm per unit)
/// whose frame is turned about Z with the table normal `(0.6, 0.8, 0)`, centred at
/// `(5, 4, 3)` mm in a 100 mm^3 rough: the table is tilted `acos(0.8) = 36.87` degrees
/// from Top and the stone box is 2.8 x 2.8 x 2.0 mm.
fn exact_fit_layout() -> RoughLayout {
    let corner = |bit: usize, at: usize| if (bit >> at) & 1 == 0 { -1.0 } else { 1.0 };
    let hull = DesignHull {
        entry_id: 7,
        vertices: (0..8)
            .map(|bit| [corner(bit, 0), corner(bit, 1), corner(bit, 2)])
            .collect(),
        volume: 8.0,
        width: 2.0,
    };
    let fit = SingleFit {
        entry_id: 7,
        pose: StonePose {
            center_mm: [5.0, 4.0, 3.0],
            axes: [[0.8, -0.6, 0.0], [0.6, 0.8, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        },
        volume_mm3: 8.0,
        carat: 0.106,
    };
    layout_from_single_fit(&fit, &hull, 100.0)
}

/// A stone turned by hand stays the design its results name. The
/// hull is read from the library entry (7 here) while an opened plan calls the design 3; a
/// layout taken from the hull alone renames the stone.
#[test]
fn a_rebuilt_exact_fit_keeps_the_id_the_results_name_it_by() {
    let hull = DesignHull {
        entry_id: 7,
        vertices: vec![
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [0.0, 1.0, -1.0],
            [0.0, 0.0, 1.0],
        ],
        volume: 4.0,
        width: 2.0,
    };
    let fit = SingleFit {
        entry_id: 7,
        pose: StonePose {
            center_mm: [5.0, 4.0, 3.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        },
        volume_mm3: 4.0,
        carat: 0.05,
    };
    let tail = [stone(12, 0.5)];
    let rebuilt = rebuilt_exact_fit(&fit, &hull, 3, 100.0, &tail);
    let ids: Vec<i64> = rebuilt.stones.iter().map(|stone| stone.entry_id).collect();
    assert_eq!(ids, [3, 12]);
    assert!((rebuilt.total_carat - 0.55).abs() < 1e-12);
}

/// The four-stone layout the planner returns for equal cubes in a 10 x 10 x 5 mm block
/// with no kerf, allowance or skin.
fn planned_four_stone_layout() -> RoughLayout {
    let rough = RoughBlock {
        x_mm: 10.0,
        y_mm: 10.0,
        z_mm: 5.0,
    };
    let settings = PlanSettings {
        max_designs: 1,
        max_stones: 0,
        kerf_mm: 0.0,
        allowance_mm: 0.0,
        skin_mm: 0.0,
        min_width_mm: 0.01,
        specific_gravity: 2.65,
    };
    let cube = CandidateDesign {
        entry_id: 1,
        width: 1.0,
        length: 1.0,
        height: 1.0,
        volume: 1.0,
        orientation: None,
    };
    plan_rough(&rough, &settings, &[cube], &mut |_| true)
        .expect("the plan is not cancelled")
        .into_iter()
        .find(|layout| layout.stone_count() == 4)
        .expect("four cubes fill the block, so a four-stone layout is ranked")
}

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

/// A layout whose stones sit in one slab and one bar, one 5 mm piece each.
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

fn saw_layout(order: CutOrder, slabs: Vec<SlabCut>) -> RoughLayout {
    RoughLayout {
        cut_order: order,
        stones: Vec::new(),
        cut_plan: CutPlan { slabs },
        total_carat: 0.0,
        total_volume_mm3: 0.0,
        yield_fraction: 0.0,
        exact_fit: false,
    }
}

fn slab(thickness_mm: f64, bars: &[(f64, &[f64])]) -> SlabCut {
    SlabCut {
        thickness_mm,
        bars: bars
            .iter()
            .map(|&(width_mm, pieces)| BarCut {
                width_mm,
                pieces_mm: pieces.to_vec(),
            })
            .collect(),
    }
}

/// Only a click that selects an existing design row is a selection.
/// Judging by the sign of the clicked index alone counts the deselection and the stale rows.
#[test]
fn only_an_existing_row_can_be_selected_and_a_second_click_clears_it() {
    let layouts = vec![layout(vec![stone(3, 0.5), stone(7, 0.4)])];
    assert_eq!(design_click(&layouts, (0, -1), 0, 1), Some(1));
    assert_eq!(
        design_click(&layouts, (0, 1), 0, 1),
        Some(-1),
        "toggled off"
    );
    assert_eq!(design_click(&layouts, (0, 1), 0, 0), Some(0), "another row");
    assert_eq!(design_click(&layouts, (-1, -1), 0, 1), Some(1));
    assert_eq!(design_click(&layouts, (0, -1), 0, 2), None, "no third row");
    assert_eq!(design_click(&layouts, (0, -1), 0, -1), None);
    assert_eq!(
        design_click(&layouts, (0, -1), 1, 0),
        None,
        "a stale result"
    );
    assert_eq!(design_click(&layouts, (0, -1), -1, 0), None);

    assert!(newly_selected_result(2, -1, 0));
    assert!(newly_selected_result(2, 0, 1));
    assert!(!newly_selected_result(2, 1, 1), "already selected");
    assert!(!newly_selected_result(2, 0, 2), "no third result");
    assert!(
        !newly_selected_result(2, 0, -1),
        "the rough is not a result"
    );
}

/// The library is asked for the entry a design resolved to, and
/// each stone is drawn by the standing of its own source design.
#[test]
fn a_design_is_found_and_drawn_by_the_standing_of_its_source_id() {
    let layouts = [layout(vec![
        stone(3, 0.1),
        stone(7, 0.1),
        stone(9, 0.1),
        stone(15, 0.1),
    ])];
    // 3 was found again as local entry 7, which is not the missing source 7.
    let statuses = BTreeMap::from([
        (
            3,
            DesignStatus::MatchedByTitle {
                resolved_entry_id: 7,
            },
        ),
        (7, DesignStatus::Deleted),
        (9, DesignStatus::Changed),
        (15, DesignStatus::Unchanged),
    ]);
    assert_eq!(local_design_ids(&layouts, &statuses), [7, 9, 15]);
    assert_eq!(
        stone_draws(&layouts[0], &statuses),
        BTreeMap::from([
            (3, StoneDraw::Matched(7)),
            (7, StoneDraw::Deleted),
            (9, StoneDraw::Changed(9)),
            (15, StoneDraw::Design(15)),
        ])
    );
    assert_eq!(
        stone_draws(&layouts[0], &BTreeMap::new())[&3],
        StoneDraw::Design(3)
    );
    assert_eq!(local_design_ids(&layouts, &BTreeMap::new()), [3, 7, 9, 15]);

    // Two designs that swapped numbers each keep their own stone.
    let found = |local| DesignStatus::MatchedByTitle {
        resolved_entry_id: local,
    };
    let swapped = BTreeMap::from([(3, found(7)), (7, found(3))]);
    let pair = layout(vec![stone(3, 0.1), stone(7, 0.1)]);
    assert_eq!(
        stone_draws(&pair, &swapped),
        BTreeMap::from([(3, StoneDraw::Matched(7)), (7, StoneDraw::Matched(3))])
    );
}

#[test]
fn a_count_beyond_the_windows_numbers_is_the_largest_one() {
    assert_eq!(to_i32(0), 0);
    assert_eq!(to_i32(7), 7);
    assert_eq!(to_i32(usize::MAX), i32::MAX);
}

#[test]
fn an_exact_fit_has_no_saw_work() {
    let fit = exact_fit_layout();
    assert!(fit.exact_fit);
    assert_eq!(format_saw_work(&fit, [10.0, 8.0, 6.0], 0.3, 2.65), "");
}

#[test]
fn a_planned_layout_needs_one_cut_fewer_than_it_has_stones() {
    let layout = planned_four_stone_layout();
    assert!(!layout.exact_fit);
    assert_eq!(
        format_saw_work(&layout, [10.0, 10.0, 5.0], 0.0, 2.65),
        "3 cuts · kerf loss ≤ 0.00 ct"
    );
}

#[test]
fn carat_and_weighed_yield_texts() {
    assert_eq!(format_total_carat(3.714), "3.71 ct");
    assert_eq!(
        format_weighed_yield(3.71, Some(9.54)),
        "38.9 % of 9.54 ct weighed"
    );
    assert_eq!(format_weighed_yield(3.71, None), "");
    assert_eq!(format_weighed_yield(3.71, Some(-1.0)), "");
}

#[test]
fn saw_work_counts_every_pass_with_the_cross_section_it_saws() {
    // Two slabs; the first has two bars (the first of two pieces), the second one bar
    // with one piece: 1 slab cut + 1 bar cut + 1 piece cut.
    let plan = vec![
        slab(4.0, &[(3.0, &[2.0, 3.0]), (4.0, &[5.0])]),
        slab(5.0, &[(8.0, &[6.0])]),
    ];
    let rough = [10.0, 8.0, 6.0];
    // Xyz: the slab cut saws y * z = 48, the bar cut 4 (thickness) * 6 (z) = 24, the
    // piece cut 4 (thickness) * 3 (bar width) = 12: 84 mm² of kerf at 0.5 mm and
    // SG 2 is 84 * 0.5 * 2 / 200 = 0.42 ct.
    let xyz = saw_layout(CutOrder::Xyz, plan.clone());
    assert_eq!(
        format_saw_work(&xyz, rough, 0.5, 2.0),
        "3 cuts · kerf loss ≤ 0.42 ct"
    );
    // Yxz: slabs across y, so the slab cut saws x * z = 60 and the bar cut 4 * 6.
    let yxz = saw_layout(CutOrder::Yxz, plan);
    assert_eq!(
        format_saw_work(&yxz, rough, 0.5, 2.0),
        "3 cuts · kerf loss ≤ 0.48 ct"
    );
}

/// The advertised "kerf loss ≤" figure never lies below the real loss: 0.4221 ct is shown
/// as 0.43, not as the nearest 0.42.
#[test]
fn the_kerf_upper_bound_rounds_up() {
    let plan = vec![
        slab(4.0, &[(3.0, &[2.0, 3.0]), (4.0, &[5.0])]),
        slab(5.0, &[(8.0, &[6.0])]),
    ];
    let xyz = saw_layout(CutOrder::Xyz, plan);
    assert_eq!(
        format_saw_work(&xyz, [10.0, 8.0, 6.0], 0.5, 2.01),
        "3 cuts · kerf loss ≤ 0.43 ct"
    );
}

#[test]
fn a_single_piece_needs_no_cut_and_one_cut_is_singular() {
    let uncut = saw_layout(CutOrder::Xyz, vec![slab(5.0, &[(4.0, &[3.0])])]);
    assert_eq!(
        format_saw_work(&uncut, [5.0, 4.0, 3.0], 0.3, 2.65),
        "0 cuts · kerf loss ≤ 0.00 ct"
    );
    let one = saw_layout(CutOrder::Xyz, vec![slab(5.0, &[(4.0, &[3.0, 3.0])])]);
    assert!(format_saw_work(&one, [5.0, 4.0, 6.0], 0.3, 2.65).starts_with("1 cut ·"));
}

#[test]
fn the_cut_order_names_the_axes_of_the_three_stages() {
    let layout = saw_layout(CutOrder::Yxz, Vec::new());
    assert_eq!(
        format_cut_order(&layout),
        "slabs across Y, bars across X, pieces across Z"
    );
}

#[test]
fn the_palette_color_repeats_after_its_last_color() {
    assert_eq!(palette_color(0), palette_color(PALETTE.len()));
    assert_ne!(palette_color(0), palette_color(1));
}

#[test]
fn preview_pixels_decode_png_bytes_row_by_row() {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

    let pixels = [
        [10_u8, 20, 30, 255],
        [40, 50, 60, 128],
        [70, 80, 90, 0],
        [100, 110, 120, 200],
    ];
    let raw: Vec<u8> = pixels.iter().flatten().copied().collect();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&raw, 2, 2, ExtendedColorType::Rgba8)
        .expect("the PNG encodes");
    let decoded = decode_preview_pixels(&png).expect("the PNG decodes");
    assert_eq!((decoded.width, decoded.height), (2, 2));
    assert_eq!(decoded.rgba, raw);
    assert_eq!(decode_preview_pixels(b"not an image"), None);
}

#[test]
fn a_legend_name_is_the_first_word_of_the_title() {
    assert_eq!(
        short_names(&["Oval Brilliant 02.1", "Cushion 02.1", "Emerald cut"]),
        ["Oval", "Cushion", "Emerald"]
    );
    assert_eq!(short_names(&["Round"]), ["Round"]);
    assert_eq!(short_names(&[]), Vec::<String>::new());
}

#[test]
fn designs_that_would_read_alike_get_more_of_their_title() {
    assert_eq!(
        short_names(&["Oval Brilliant", "Oval Step", "Cushion"]),
        ["Oval Brilliant", "Oval Step", "Cushion"]
    );
    assert_eq!(
        short_names(&["Oval Step 1", "Oval Step 2", "Round"]),
        ["Oval Step 1", "Oval Step 2", "Round"]
    );
    // A library title that is missing stays "Design #id", whole.
    assert_eq!(
        short_names(&["Design #4", "Design #12"]),
        ["Design #4", "Design #12"]
    );
}

#[test]
fn a_badge_is_the_label_in_sentence_case_without_its_unrefined_note() {
    assert_eq!(badge_of("Best Orientation (Unrefined)"), "Best orientation");
    assert_eq!(badge_of("Balanced (Unrefined)"), "Balanced");
    assert_eq!(badge_of("Best Yield"), "Best yield");
    assert_eq!(badge_of(""), "");
    assert_eq!(badge_of("  "), "");
}

#[test]
fn a_yield_bar_is_the_share_of_the_heaviest_layout() {
    let mut heavy = layout(vec![stone(1, 4.0)]);
    let mut light = layout(vec![stone(1, 1.0)]);
    heavy.total_carat = 4.0;
    light.total_carat = 3.0;
    // The list is in rank order, which need not be the order of weight.
    let shares = relative_yields(&[light.clone(), heavy]);
    assert!((shares[0] - 0.75).abs() < 1e-6, "{shares:?}");
    assert!((shares[1] - 1.0).abs() < 1e-6, "{shares:?}");
    light.total_carat = 0.0;
    assert_eq!(relative_yields(&[light]), [0.0]);
    assert_eq!(relative_yields(&[]), Vec::<f32>::new());
}

#[test]
fn the_stones_are_grouped_by_design_in_one_pass() {
    let stones = vec![stone(9, 1.0), stone(4, 2.0), stone(9, 3.0)];
    let layout = layout(stones);
    let groups = stones_by_design(&layout);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[&9].len(), 2);
    assert!(
        (groups[&9][1].carat - 3.0).abs() < 1e-12,
        "layout order kept"
    );
    assert_eq!(groups[&4].len(), 1);
}

#[test]
fn a_multi_part_stage_lists_its_sizes() {
    assert_eq!(
        stage_phrase(Axis::X, "slab", &[8.1, 8.1, 7.8]),
        "cut X into 3 slabs: 8.10 / 8.10 / 7.80 mm"
    );
}

#[test]
fn a_single_part_stage_says_no_cut() {
    assert_eq!(
        capitalise(&stage_phrase(Axis::Y, "bar", &[12.0])),
        "No cut along Y (one bar, 12.00 mm)"
    );
}

#[test]
fn a_matched_design_links_to_the_entry_it_resolved_to_and_a_deleted_one_has_none() {
    use pleochroma_cut_core::rough_plan::saved::staleness::DesignStatus;

    let statuses = BTreeMap::from([
        (
            3,
            DesignStatus::MatchedByTitle {
                resolved_entry_id: 30,
            },
        ),
        (7, DesignStatus::Deleted),
        (9, DesignStatus::Changed),
        (11, DesignStatus::Unchanged),
    ]);
    assert_eq!(effective_id(&statuses, 3), Some(30));
    assert_eq!(effective_id(&statuses, 30), Some(30));
    assert_eq!(effective_id(&statuses, 7), None);
    assert_eq!(effective_id(&statuses, 9), Some(9));
    assert_eq!(effective_id(&statuses, 11), Some(11));
}

#[test]
fn the_group_order_is_most_stones_first_then_entry_id() {
    let layout = layout(vec![
        stone(9, 1.0),
        stone(3, 1.0),
        stone(5, 1.0),
        stone(5, 1.0),
        stone(3, 1.0),
        stone(7, 1.0),
    ]);
    // Two each of 3 and 5 (lower id first), then the singles 7 and 9.
    assert_eq!(group_order(&layout), vec![(3, 2), (5, 2), (7, 1), (9, 1)]);
}

#[test]
fn the_size_line_of_a_group_reads_alike_or_as_a_range() {
    let one = [stone(3, 1.2)];
    let one: Vec<&PlacedStone> = one.iter().collect();
    assert_eq!(group_detail(&one), "4.60 x 4.60 x 4.60 mm, 1.20 ct");
    let two = [stone(3, 1.2), stone(3, 1.2)];
    let two: Vec<&PlacedStone> = two.iter().collect();
    assert_eq!(group_detail(&two), "4.60 x 4.60 x 4.60 mm, 1.20 ct each");
    let mut bigger = stone(3, 2.5);
    bigger.stone_size_mm = [6.0, 6.0, 4.0];
    let range = [stone(3, 1.2), bigger];
    let range: Vec<&PlacedStone> = range.iter().collect();
    assert_eq!(
        group_detail(&range),
        "1.20 to 2.50 ct each, largest 6.00 x 6.00 x 4.00 mm"
    );
    assert_eq!(group_detail(&[]), "");
}

/// Five stones (entry ids 11 to 15) in a plan of two slabs: the first has two bars
/// (two pieces, then one), the second one bar of two pieces.
fn five_piece_layout() -> RoughLayout {
    let bar = |width_mm: f64, pieces_mm: &[f64]| BarCut {
        width_mm,
        pieces_mm: pieces_mm.to_vec(),
    };
    let mut layout = layout((11..=15).map(|id| stone(id, 1.0)).collect());
    layout.cut_order = CutOrder::Xyz;
    layout.cut_plan = CutPlan {
        slabs: vec![
            SlabCut {
                thickness_mm: 4.0,
                bars: vec![bar(3.0, &[2.0, 3.0]), bar(4.0, &[5.0])],
            },
            SlabCut {
                thickness_mm: 5.0,
                bars: vec![bar(8.0, &[6.0, 1.0])],
            },
        ],
    };
    layout
}

#[test]
fn piece_positions_count_slab_bar_and_piece_from_one() {
    // Slab 1 / bar 1 holds pieces 1 and 2, bar 2 piece 1; slab 2 / bar 1 pieces 1, 2.
    assert_eq!(
        piece_positions(&five_piece_layout()),
        [(1, 1, 1), (1, 1, 2), (1, 2, 1), (2, 1, 1), (2, 1, 2)]
    );
}

#[test]
fn piece_positions_are_empty_when_they_would_be_wrong() {
    // Four stones for five pieces: no stone can be named by a position.
    let none = Vec::<(usize, usize, usize)>::new();
    let mut short = five_piece_layout();
    short.stones.pop();
    assert_eq!(piece_positions(&short), none);
    // An exact fit has a cut plan of one piece but no saw plan to point into.
    assert_eq!(piece_positions(&exact_fit_layout()), none);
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
fn the_plan_text_numbers_each_stone_as_its_position_says() {
    let layout = five_piece_layout();
    let titles: BTreeMap<i64, String> = (11..=15)
        .map(|id| (id, format!("Stone {}", id - 10)))
        .collect();
    let lines = piece_lines(&cut_plan_text(&layout, &titles, 0.3));
    let positions = piece_positions(&layout);
    assert_eq!(lines.len(), 5);
    for (index, (slab, bar, piece, name)) in lines.iter().enumerate() {
        // Stone `index` was given the title "Stone {index + 1}".
        assert_eq!(name, &format!("Stone {}", index + 1));
        assert_eq!((*slab, *bar, *piece), positions[index], "stone {index}");
    }
}

#[test]
fn an_exact_fit_plan_says_where_to_put_the_stone() {
    let fit = exact_fit_layout();
    let text = cut_plan_text(&fit, &BTreeMap::new(), 0.3);
    // Table normal (0.6, 0.8, 0): acos(0.8) = 36.87 degrees from Top, shown as 37;
    // the pose centre is (5, 4, 3) mm.
    assert_eq!(
        text,
        "Exact fit, no saw plan: place the stone as shown in Orientation \
         (table tilted 37° from Top), center 5.00, 4.00, 3.00 mm"
    );
    for forbidden in ["Cut order", "Slab", "Bar", "Piece"] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn an_exact_fit_with_its_table_square_to_a_face_says_it_faces_that_face() {
    let mut fit = exact_fit_layout();
    fit.stones[0].pose.axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let text = cut_plan_text(&fit, &BTreeMap::new(), 0.3);
    assert!(text.contains("(table faces Top)"), "{text}");
    // Pointing along -X the nearest face is Left.
    fit.stones[0].pose.axes[1] = [-1.0, 0.0, 0.0];
    let text = cut_plan_text(&fit, &BTreeMap::new(), 0.3);
    assert!(text.contains("(table faces Left)"), "{text}");
}

#[test]
fn the_legend_shows_a_design_only_while_a_result_is_selected() {
    assert_eq!(legend_group(0, 2), 2);
    assert_eq!(legend_group(3, 0), 0);
    assert_eq!(legend_group(0, -1), -1, "no design picked");
    assert_eq!(legend_group(-1, 2), -1, "no result selected");
    assert_eq!(legend_group(-1, -1), -1);
}
