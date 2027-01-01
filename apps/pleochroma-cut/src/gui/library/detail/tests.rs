//! Tests for the angle-side classification, row-count filter and plane-fallback
//! logic shared across the detail module's local/remote load paths.

use super::{
    planes::{DesignFileMaterial, claim_catalogue_stone},
    shared::{count_angles_for_mode, sides_from_rows, standard_codes},
};
use crate::{
    AngleItem,
    bridge::render_thread::RenderContext,
    gui::{
        batch::test_records::angle_table_record,
        editor::resolve_catalogue_planes,
    },
};
use pleochroma_solid::preview::StoneGeometryBuf;

// --- sides_from_rows ---

/// Builds a schedule row, so tests need not write a 3-tuple literal.
fn row<'a>(facet: &'a str, angle: &'a str, index_val: &'a str) -> (&'a str, &'a str, &'a str) {
    (facet, angle, index_val)
}

/// A girdle row first, digits below the girdle, letters above it, the table last.
fn girdle_first_rows() -> [(&'static str, &'static str, &'static str); 7] {
    [
        row("G", "90.00\u{b0}", "03-09-15"),
        row("1", "44.00\u{b0}", "03-09-15"),
        row("2", "40.00\u{b0}", "06-12-18"),
        row("A", "48.00\u{b0}", "03-09-15"),
        row("B", "33.00\u{b0}", "06-12-18"),
        row("C", "18.00\u{b0}", "12-24-36"),
        row("T", "0.00\u{b0}", "Table"),
    ]
}

/// A girdle row listed first does not turn the sides round.
#[test]
fn digits_are_pavilion_letters_crown_and_the_table_is_crown() {
    let sides = sides_from_rows(girdle_first_rows().into_iter());
    assert_eq!(sides, vec![0, -1, -1, 1, 1, 1, 1]);
}

/// The angle alone marks a girdle row without a label, and the other rows without a label are
/// placed from it.
#[test]
fn an_empty_label_at_ninety_degrees_is_the_girdle() {
    let rows = [
        row("", "90.00\u{b0}", "03-09-15"),
        row("1", "44.00\u{b0}", "03-09-15"),
        row("2", "40.00\u{b0}", "03-09-15"),
        row("A", "48.00\u{b0}", "03-09-15"),
        row("B", "33.50\u{b0}", "03-09-15"),
        row("", "30.00\u{b0}", "03-09-15"),
        row("T", "0.00\u{b0}", "Table"),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![0, -1, -1, 1, 1, 1, 1]);
}

/// Lower-case letters are crown, and `g` is the table when its index says so.
#[test]
fn lower_case_letters_are_crown_and_g_can_be_the_table() {
    let rows = [
        row("a", "45.00\u{b0}", "03-09-15"),
        row("b", "45.00\u{b0}", "03-09-15"),
        row("c", "36.00\u{b0}", "03-09-15"),
        row("d", "36.00\u{b0}", "03-09-15"),
        row("e", "22.00\u{b0}", "03-09-15"),
        row("f", "22.00\u{b0}", "03-09-15"),
        row("g", "0.00\u{b0}", "Table"),
        row("1", "40.00\u{b0}", "03-09-15"),
        row("2", "41.50\u{b0}", "03-09-15"),
        row("3", "42.00\u{b0}", "03-09-15"),
        row("4", "42.50\u{b0}", "03-09-15"),
        row("5", "62.00\u{b0}", "03-09-15"),
        row("G1", "90.00\u{b0}", "03-09-15"),
        row("G2", "90.00\u{b0}", "03-09-15"),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, 0, 0]);

    // With no girdle and no table beside it, only its letter can place a row.
    let alone = sides_from_rows([row("b", "30.00\u{b0}", "06")].into_iter());
    assert_eq!(alone, vec![1]);
}

/// A row whose index says "Table" is the table whatever its letter: crown, and not numbered.
#[test]
fn the_table_is_told_by_its_index_text() {
    let rows = [
        row("a", "38.00\u{b0}", "03-09-15"),
        row("b", "46.00\u{b0}", "03-09-15"),
        row("c", "28.00\u{b0}", "03-09-15"),
        row("d", "23.75\u{b0}", "03-09-15"),
        row("e", "28.00\u{b0}", "03-09-15"),
        row("f", "0.00\u{b0}", "Table"),
        row("1", "42.00\u{b0}", "03-09-15"),
        row("2", "43.00\u{b0}", "03-09-15"),
        row("G1", "90.00\u{b0}", "03-09-15"),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![1, 1, 1, 1, 1, 1, -1, -1, 0]);
    assert_eq!(
        codes_of(&rows),
        ["C1", "C2", "C3", "C4", "C5", "f", "P1", "P2", "G1"]
    );
}

/// The `P<n>`/`C<n>` facet convention: `P`/`PF` prefixed labels are pavilion and `C`
/// prefixed labels are crown, regardless of angle or row order. This includes odd labels
/// such as `P2(G)`, `C1A` and `pf3`.
#[test]
fn classifies_the_p_n_and_c_n_facet_convention() {
    let rows = [
        row("P1", "43.00\u{b0}", ""),
        row("P2(G)", "44.00\u{b0}", ""),
        row("pf3", "45.00\u{b0}", ""),
        row("PF1", "46.00\u{b0}", ""),
        row("C1", "15.00\u{b0}", ""),
        row("C1A", "16.00\u{b0}", ""),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![-1, -1, -1, -1, 1, 1]);
}

/// `1G` tags a girdle-adjacent facet by its label, not by its angle. It must report girdle
/// (`0`), not the pavilion rule for digits with a trailing letter, which also matches it.
#[test]
fn classifies_digit_plus_trailing_g_as_girdle_not_pavilion() {
    let rows = [row("1G", "80.00\u{b0}", "")];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![0]);
}

/// Every facet label is empty, with the girdle row first and the table row last. A
/// purely positional before/after-girdle rule fails on this shape, and this test covers
/// the table-anchored branch of [`positional_fallback`]. Digit-only labels never reach
/// that branch, since the digit rule already marks them pavilion.
///
/// The rows between the girdle and the table are crown (`1`), because the table sits on
/// the far side of the girdle from row 0.
#[test]
fn positional_fallback_treats_the_tables_side_of_the_girdle_as_crown() {
    let rows = [
        row("", "90.00\u{b0}", ""), // girdle by angle threshold
        row("", "47.00\u{b0}", ""), // unlabelled, between girdle and table
        row("", "43.00\u{b0}", ""), // unlabelled, between girdle and table
        row("", "50.00\u{b0}", ""), // unlabelled, between girdle and table
        row("", "0.00\u{b0}", "Table"),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![0, 1, 1, 1, 1]);
}

/// With no table row to anchor on, an empty-labelled design falls back to the
/// before/after-girdle rule, but only when the girdle sits in the middle of the list.
#[test]
fn positional_fallback_without_a_table_row_uses_before_after_girdle_when_girdle_is_in_the_middle() {
    let rows = [
        row("", "40.00\u{b0}", ""),
        row("", "90.00\u{b0}", ""), // girdle, in the middle
        row("", "41.00\u{b0}", ""),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![1, 0, -1]);
}

/// The girdle is first, so there is no "before" side to trust. Every unlabelled row
/// reports `0` (unclassified) rather than guessing.
#[test]
fn positional_fallback_without_a_table_row_reports_zero_when_girdle_is_first() {
    let rows = [
        row("", "90.00\u{b0}", ""), // girdle, first
        row("", "41.00\u{b0}", ""),
        row("", "42.00\u{b0}", ""),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![0, 0, 0]);
}

/// Same again but the girdle is LAST -- no "after" side to trust either.
#[test]
fn positional_fallback_without_a_table_row_reports_zero_when_girdle_is_last() {
    let rows = [
        row("", "41.00\u{b0}", ""),
        row("", "42.00\u{b0}", ""),
        row("", "90.00\u{b0}", ""), // girdle, last
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![0, 0, 0]);
}

/// Several rows can sit at the girdle angle, and every one of them reports `0`. Labelled
/// rows surround them, so only the girdle-angle check is exercised, not the fallback.
#[test]
fn sides_from_rows_reports_zero_for_every_girdle_row_not_only_the_first() {
    let rows = [
        row("A", "40.00\u{b0}", ""),
        row("", "90.00\u{b0}", ""),
        row("", "90.00\u{b0}", ""),
        row("1", "41.00\u{b0}", ""),
    ];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![1, 0, 0, -1]);
}

/// A row at 89.6 degrees is a steep facet, not the girdle. Girdle angles sit at exactly
/// 90 degrees, and nothing lies between 88.73 and 90. A "steep enough" threshold would
/// wrongly take this row, so the equality-with-tolerance rule must not.
#[test]
fn a_steep_but_not_exactly_90_degree_facet_is_not_the_girdle() {
    let rows = [row("A", "89.60\u{b0}", "")];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![1]);
}

#[test]
fn sides_from_rows_reports_zero_for_unparsable_angle_text_with_no_usable_label() {
    let rows = [row("", "not a number", ""), row("", "41.00\u{b0}", "")];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides[0], 0);
}

/// With neither a girdle row nor a table row, the positional fallback has no anchor.
/// Every unlabelled row reports `0` rather than defaulting to crown.
#[test]
fn sides_from_rows_reports_zero_with_no_girdle_marker_and_no_usable_label() {
    let rows = [row("", "34.50\u{b0}", ""), row("", "42.70\u{b0}", "")];
    let sides = sides_from_rows(rows.into_iter());
    assert_eq!(sides, vec![0, 0]);
}

// --- standard_codes ---

/// The codes the Cutting Instructions tab shows for `rows`, classified the way the load
/// paths classify them (sides from the labels, then the codes from the sides).
fn codes_of(rows: &[(&str, &str, &str)]) -> Vec<String> {
    let sides = sides_from_rows(rows.iter().copied());
    let labels: Vec<(&str, &str)> = rows
        .iter()
        .map(|&(facet, _, index)| (facet, index))
        .collect();
    standard_codes(&labels, &sides)
}

/// The old 123/ABC labels read as the standard codes: digits on the pavilion side, a girdle
/// row `G`, letters on the crown side, `T` for the table, each numbered in the listed order.
#[test]
fn old_style_labels_become_standard_codes_numbered_per_block() {
    let rows = [
        row("1", "50.00\u{b0}", "12"),
        row("2", "90.00\u{b0}", "8"),
        row("3", "45.00\u{b0}", "16"),
        row("A", "35.00\u{b0}", "12"),
        row("B", "30.00\u{b0}", "8"),
        row("T", "0.00\u{b0}", "Table"),
    ];
    assert_eq!(codes_of(&rows), ["P1", "G1", "P2", "C1", "C2", "T"]);
}

/// Each block is numbered on its own, so a girdle row listed first does not shift the codes.
#[test]
fn a_girdle_listed_first_does_not_shift_the_codes() {
    assert_eq!(
        codes_of(&girdle_first_rows()),
        ["G1", "P1", "P2", "C1", "C2", "C3", "T"],
        "the original labels stay on the rows themselves; only the shown code changes"
    );
}

/// A label that already follows the standard (`P1`, `C1`, `G1`, `PF1`, `Table`) is kept
/// exactly as the catalogue wrote it.
#[test]
fn standard_labels_stay_as_they_are() {
    let rows = [
        row("P1", "40.00\u{b0}", ""),
        row("P2", "41.00\u{b0}", ""),
        row("G1", "90.00\u{b0}", ""),
        row("C1", "34.00\u{b0}", ""),
        row("Table", "0.00\u{b0}", "Table"),
    ];
    assert_eq!(codes_of(&rows), ["P1", "P2", "G1", "C1", "Table"]);
}

/// A standard row takes its place in the numbering: the old-style row after `P1` is `P2`,
/// as `compute_tier_labels` would number the tiers. A preform (`PF`) facet has its own
/// numbering and does not take a `P` number.
#[test]
fn an_old_style_row_is_numbered_after_the_standard_rows_of_its_block() {
    let mixed = [row("P1", "40.00\u{b0}", ""), row("2", "42.00\u{b0}", "")];
    assert_eq!(codes_of(&mixed), ["P1", "P2"]);
    let preform = [row("PF1", "60.00\u{b0}", ""), row("1", "41.00\u{b0}", "")];
    assert_eq!(codes_of(&preform), ["PF1", "P1"]);
}

/// A girdle-adjacent `1G` is a girdle row, a lower-case `t` is the table, and a digit row
/// at exactly 90 degrees is the girdle too.
#[test]
fn girdle_adjacent_labels_and_a_lower_case_table_read_correctly() {
    let rows = [
        row("1G", "47.00\u{b0}", ""),
        row("5", "90.00\u{b0}", ""),
        row("t", "0.00\u{b0}", ""),
    ];
    assert_eq!(codes_of(&rows), ["G1", "G2", "T"]);
}

/// A row with no label gets the code of its block when the side is known, and nothing when
/// it is not (a row no block can be told for is never guessed at).
#[test]
fn an_unlabelled_row_gets_a_code_only_when_its_side_is_known() {
    let rows: [(&str, &str); 3] = [("", ""), ("", ""), ("", "")];
    assert_eq!(standard_codes(&rows, &[-1, 1, 0]), ["P1", "C1", ""]);
}

// --- count_angles_for_mode ---

fn angle_item(side: i32) -> AngleItem {
    AngleItem {
        order_idx: 0,
        side,
        facet: "P1".into(),
        code: "P1".into(),
        angle: "0.0".into(),
        index_val: "".into(),
        index_list: "".into(),
        notes: "".into(),
        second_line: "".into(),
        table_row: -1,
    }
}

/// Mode 0 (All) counts every row regardless of side, including girdle/unparsed
/// rows (`side == 0`).
#[test]
fn mode_all_counts_every_row() {
    let angles = [
        angle_item(-1),
        angle_item(1),
        angle_item(0),
    ];
    assert_eq!(count_angles_for_mode(&angles, 0), 3);
}

/// Mode 1 (Pavilion) counts only `side < 0` rows, the rule the page asks for each row.
#[test]
fn mode_pavilion_counts_only_negative_side_rows() {
    let angles = [
        angle_item(-1),
        angle_item(-1),
        angle_item(1),
        angle_item(0),
    ];
    assert_eq!(count_angles_for_mode(&angles, 1), 2);
}

/// Mode 2 (Crown) counts only `side > 0` rows.
#[test]
fn mode_crown_counts_only_positive_side_rows() {
    let angles = [
        angle_item(-1),
        angle_item(1),
        angle_item(1),
        angle_item(0),
    ];
    assert_eq!(count_angles_for_mode(&angles, 2), 2);
}

/// An empty angle list counts to zero under every mode, rather than panicking.
#[test]
fn empty_angle_list_counts_to_zero_under_every_mode() {
    for mode in [0, 1, 2] {
        assert_eq!(count_angles_for_mode(&[], mode), 0);
    }
}

/// The sides from [`sides_from_rows`], loaded into `AngleItem`s, give the counts behind the
/// three filter segments of the page.
#[test]
fn the_filter_counts_agree_with_the_sides() {
    let sides = sides_from_rows(girdle_first_rows().into_iter());
    let angles: Vec<_> = sides.into_iter().map(angle_item).collect();
    assert_eq!(count_angles_for_mode(&angles, 0), 7); // All
    assert_eq!(count_angles_for_mode(&angles, 1), 2); // Pavilion: 1, 2
    assert_eq!(count_angles_for_mode(&angles, 2), 4); // Crown: A, B, C, T
}

/// A Library row's claim carries the planes its design frosts, and a following claim of a
/// polished row clears them: the viewport shows the finish the thumbnail and the editor show.
#[test]
fn a_catalogue_claim_sets_the_frosted_planes_and_a_polished_claim_clears_them() {
    let planes = resolve_catalogue_planes(&angle_table_record()).planes;
    let mut ctx = RenderContext::default();

    let frosted = StoneGeometryBuf {
        frosted: vec![3, 9],
        ..StoneGeometryBuf::planes_only(planes.clone())
    };
    assert!(claim_catalogue_stone(&mut ctx, 7, frosted, Some((96, 0.0))));
    assert_eq!(ctx.active_frosted.as_slice(), [3, 9]);

    let polished = StoneGeometryBuf::planes_only(planes);
    assert!(claim_catalogue_stone(
        &mut ctx,
        8,
        polished,
        Some((96, 0.0))
    ));
    assert_eq!(ctx.active_frosted.as_slice(), [] as [u32; 0]);
}

/// The angle-table path has no design file: its resolution converts to nothing.
#[test]
fn the_angle_table_resolution_carries_no_file_material() {
    let resolved = resolve_catalogue_planes(&angle_table_record());
    let design = DesignFileMaterial::from(&resolved);
    assert!(design.selection.is_none());
    assert!(design.custom_snapshot.is_none());
    assert_eq!(design.stone_width_mm(), 0.0);
}

/// A window whose pane shows the design 7 at revision 5: title "Old", shape "Round".
fn pane_of_an_old_design() -> crate::MainWindow {
    use crate::{FileItem, LibraryModel};
    use slint::{ComponentHandle, ModelRc, VecModel};

    let ui = crate::MainWindow::new().expect("the window is built");
    let file = FileItem {
        name: "pane.asc".into(),
        ..FileItem::default()
    };
    super::target::CommittedDetail::show_for_test(&ui, 7, "local://7", vec![file]);
    let model = ui.global::<LibraryModel>();
    let mut detail = model.get_current_detail();
    detail.title = "Old".into();
    detail.shape = "Round".into();
    model.set_current_detail(detail);
    let options = vec!["Oval".into(), "Round".into()];
    model.set_shape_picker_options(ModelRc::new(VecModel::from(options)));
    model.set_shape_picker_current_index(1);
    model.set_detail_status("x".into());
    ui
}

/// An own edit changes the pane in place; the design is loaded again only where the pane cannot
/// know the answer.
#[test]
fn an_own_edit_changes_the_pane_and_not_the_picture() {
    use super::target::{CommittedDetail, PaneChange, follow_edit};
    use crate::{LibraryModel, gui::library::row_write::RowRevision};
    use slint::{ComponentHandle, Model};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("pane.db");
        let db = pleochroma_vault::db::sqlite::Database::new(path.to_str()).unwrap();
        let id = db
            .save_diagram_entry(
                &pleochroma_vault::model::entry::FacetingDiagramEntry {
                    title: "Old".to_owned(),
                    url: "local://pane.asc".to_owned(),
                    design_id: String::new(),
                },
                pleochroma_vault::local::LOCAL_SOURCE_ID,
            )
            .unwrap();
        let row: RowRevision = crate::gui::library::own_writes::loaded(&db, id);
        let title = || PaneChange::Title("New".to_owned());
        let shape = |text: &str| PaneChange::Shape(text.to_owned());

        // The change, the stamp after it, the picture (ready, failed, measured); then the
        // answer, title, shape, its index and the revision.
        for (change, stamp, picture, answer, pane) in [
            (
                PaneChange::Nothing,
                6,
                (false, false, false),
                true,
                ("Old", "Round", 1, "5"),
            ),
            (title(), 6, (true, false, true), true, ("New", "Round", 1, "6")),
            (title(), 6, (false, true, false), true, ("New", "Round", 1, "6")),
            (title(), 6, (false, false, false), false, ("Old", "Round", 1, "5")),
            (title(), 5, (false, false, false), true, ("Old", "Round", 1, "5")),
            (shape("Oval"), 6, (true, false, true), true, ("Old", "Oval", 0, "6")),
            (shape(""), 6, (true, false, true), true, ("Old", "", -1, "6")),
            (shape("Oval"), 6, (true, false, false), false, ("Old", "Round", 1, "5")),
            (shape("Heart"), 6, (true, false, true), false, ("Old", "Round", 1, "5")),
        ] {
            let case = format!("{change:?} {stamp} {picture:?}");
            let ui = pane_of_an_old_design();
            let model = ui.global::<LibraryModel>();
            let (ready, failed, measured) = picture;
            model.set_detail_geometry_ready(ready);
            model.set_detail_geometry_failed(failed);
            model.set_detail_geometry_measured(measured);
            let request = model.get_detail_request();
            let mut after = row.clone();
            after.updated_at = Some(stamp);

            assert_eq!(follow_edit(&ui, &change, &after), answer, "{case}");

            let detail = model.get_current_detail();
            let index = model.get_shape_picker_current_index();
            let revision = model.get_detail_revision();
            let shown = (
                detail.title.as_str(),
                detail.shape.as_str(),
                index,
                revision.as_str(),
            );
            assert_eq!(shown, pane, "{case}");
            assert_eq!(model.get_current_files().row_count(), 1, "{case}");
            assert_eq!(model.get_detail_status().as_str(), "x", "{case}");
            assert_eq!(model.get_detail_request(), request, "{case}");
            assert_eq!(model.get_detail_geometry_ready(), ready, "{case}");
            assert_eq!(model.get_detail_geometry_failed(), failed, "{case}");
            assert_eq!(model.get_detail_geometry_measured(), measured, "{case}");
            let captured = CommittedDetail::capture(&ui).expect("the detail stays committed");
            assert_eq!(captured.revision.as_str(), pane.3, "{case}");
        }
    });
}

/// Some stored rows hold U+FFFD in place of the degree sign: the angle still counts.
#[test]
fn a_mangled_degree_sign_does_not_lose_the_girdle() {
    let alone = sides_from_rows([row("", "90.00\u{fffd}", "")].into_iter());
    assert_eq!(alone, vec![0]);
    let rows = [
        row("", "90.00\u{fffd}", ""),
        row("", "40", ""),
        row("T", "0", "Table"),
    ];
    assert_eq!(sides_from_rows(rows.into_iter()), vec![0, 1, 1]);
}

/// No test name and no comment here speaks of a design by number.
#[test]
fn the_tests_name_no_published_design() {
    let source =
        pleochroma_cut_test_support::app_source::source("src/gui/library/detail/tests.rs");
    for phrase in [
        concat!("real_", "detail"),
        concat!("cata", "logue design "),
    ] {
        assert!(!source.text().contains(phrase), "{phrase}");
    }
}

mod cards;
mod loading;
