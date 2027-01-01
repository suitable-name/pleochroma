//! Compare the complete view rows to independently printed sheets.

use super::brilliant;
use crate::{
    explore_view::{SheetChangeRowView, SheetChangeTag, breakable_indices, sheet_change_rows},
    solve_policy::{tests::over_the_plane_cap, usable_geometry},
    test_support::{
        LOWER_GIRDLE, PAVILION_MAIN, brilliant_session, girdle_main_corner, tier, tier_with_indices,
    },
};
use SheetChangeTag::{Changed, Moved, New, Removed};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    CutSheetRow, CuttingSheet, Design, PreformSpec, TierId, format_sheet_indices_on_gear,
};

#[test]
fn an_index_list_breaks_only_after_a_hyphen() {
    for (text, expected) in [
        ("41.00\u{b0} 96-12-24", "41.00\u{b0} 96-\u{200b}12-\u{200b}24"),
        ("41.00\u{b0} 96", "41.00\u{b0} 96"),
        ("-0.50\u{b0} 96-12", "-0.50\u{b0} 96-\u{200b}12"),
        ("A-B 1-", "A-B 1-"),
        ("", ""),
        ("removed", "removed"),
        ("P1-A 3-", "P1-A 3-"),
        ("0.5-1.5", "0.5-\u{200b}1.5"),
    ] {
        let marked = breakable_indices(text);
        assert_eq!(marked, expected, "{text:?}");
        assert_eq!(marked.replace('\u{200b}', ""), text);
    }
}

struct Printed {
    sheet: CuttingSheet,
    flat_codes: Vec<String>,
    teeth: u32,
}

impl Printed {
    fn new(design: &Design) -> Self {
        let solved = design.solve().expect("the fixture solves");
        assert!(usable_geometry(design, &solved));
        Self {
            sheet: design
                .try_cutting_sheet(&solved)
                .expect("a complete fixture"),
            flat_codes: design
                .tier_codes()
                .flat
                .iter()
                .map(|t| t.code.clone())
                .collect(),
            teeth: design.meta.gear_teeth_abs(),
        }
    }

    fn flat(&self, index: usize) -> &CutSheetRow {
        self.sheet
            .rows
            .iter()
            .find(|row| row.code == self.flat_codes[index])
            .expect("the printed sheet contains this flat code")
    }

    fn description(&self, index: usize) -> String {
        let row = self.flat(index);
        let teeth = format_sheet_indices_on_gear(&row.indices, self.teeth);
        format!("{:.2}° {teeth}", row.angle_deg)
    }
}

/// Each pair names the expected stored positions. Look up both printed rows by their codes.
fn assert_rows(
    base: &Design,
    path: &Design,
    expected: &[(SheetChangeTag, Option<usize>, Option<usize>)],
) {
    let before = Printed::new(base);
    let after = Printed::new(path);
    let rows = sheet_change_rows(base, path);
    assert_eq!(rows.len(), expected.len(), "{rows:#?}");
    for (row, &(tag, old, new)) in rows.iter().zip(expected) {
        let printed = new.map_or_else(|| before.flat(old.expect("removed row")), |i| after.flat(i));
        assert_eq!(
            row,
            &SheetChangeRowView {
                tag,
                order: u32::try_from(printed.sequence).expect("small fixture"),
                code: printed.code.clone(),
                name: printed.name.clone(),
                from: old.map_or_else(String::new, |i| before.description(i)),
                to: new.map_or_else(String::new, |i| after.description(i)),
                meets: new.map_or_else(String::new, |i| after.flat(i).meet_instruction.clone()),
            }
        );
    }
}

#[test]
fn flat_changes_follow_the_path_then_removals_follow_the_base_sheet() {
    let mut base = brilliant();
    let tools = Design::concave_fixture();
    base.concave_tiers = tools.concave_tiers;
    base.ensure_tier_ids();
    let mut path = base.clone();
    path.concave_tiers[0].name.push_str(" edited");
    let selection = [2_usize, 4, 0, 5, 1];
    path.tiers = selection.iter().map(|&i| base.tiers[i].clone()).collect();
    path.tier_ids = selection.iter().map(|&i| base.tier_ids[i]).collect();
    path.tier_ids[4] = TierId(9_999);
    path.tiers[4].name = "New crown".to_owned();
    for i in 0..4 {
        path.tier_notes.insert(i, "Polish".to_owned());
    }
    // The table moves from storage position 0 to 2. Both sheets print it last.
    assert_rows(
        &base,
        &path,
        &[
            (Changed, Some(4), Some(1)),
            (Changed, Some(5), Some(3)),
            (Changed, Some(2), Some(0)),
            (New, None, Some(4)),
            (Changed, Some(0), Some(2)),
            (Removed, Some(6), None),
            (Removed, Some(7), None),
            (Removed, Some(1), None),
            (Removed, Some(3), None),
        ],
    );
    assert_eq!(
        [New, Changed, Moved, Removed].map(SheetChangeTag::label),
        ["New", "Changed", "Moved", "Removed"]
    );
}

#[test]
fn ids_win_over_names_and_each_side_prints_its_own_gear() {
    let mut base = brilliant();
    base.ensure_tier_ids();
    base.tiers[2].indices = vec![0.0, 24.0, 48.0, 72.0];
    let mut path = base.clone();
    path.meta.gear_teeth = 120;
    path.tiers.swap(0, 2);
    path.tier_ids.swap(0, 2);
    path.tiers[0].name.clone_from(&base.tiers[0].name);
    path.tiers[2].name.clone_from(&base.tiers[2].name);
    let rows = sheet_change_rows(&base, &path);
    let crown = rows
        .iter()
        .find(|r| r.name == base.tiers[0].name)
        .expect("renamed crown");
    assert_eq!(crown.tag, Changed);
    assert_eq!(crown.from, "34.50° 96-24-48-72");
    assert_eq!(crown.to, "34.50° 120-24-48-72");
    assert_eq!(crown.from, Printed::new(&base).description(2));
    assert_eq!(crown.to, Printed::new(&path).description(0));
}

/// The girdle always cuts first. Reordering the stored rows leaves both instructions intact.
fn pinned_gear_change() -> (Design, Design) {
    let mut base = Design::fresh(PreformSpec::block(2.0, 1.0, 4.0), 96, 4, 1.62);
    base.tiers.extend([
        tier_with_indices(
            "Girdle",
            90.0,
            &[0.0, 24.0, 48.0, 72.0],
            MeetConstraint::ScaleReference(1.0),
        ),
        tier_with_indices(
            "Crown",
            35.0,
            &[12.0, 36.0, 60.0, 84.0],
            MeetConstraint::ScaleReference(0.65),
        ),
    ]);
    base.ensure_tier_ids();
    let mut path = base.clone();
    path.meta.gear_teeth = 120;
    (base, path)
}

fn assert_gear_print(base: &Design, path: &Design, girdle: usize) {
    let before = Printed::new(base);
    let after = Printed::new(path);
    for (old, new) in [(0, girdle), (1, 1 - girdle)] {
        assert_eq!(base.tiers[old], path.tiers[new]);
        assert_eq!(base.tier_ids[old], path.tier_ids[new]);
        let was = before.flat(old);
        let now = after.flat(new);
        assert_eq!(was.mast.to_bits(), now.mast.to_bits());
        assert_eq!(was.meet_instruction, now.meet_instruction);
    }
    assert_eq!(before.description(0), "90.00° 96-24-48-72");
    assert_eq!(after.description(girdle), "90.00° 120-24-48-72");
    assert_eq!(before.description(1), after.description(1 - girdle));
}

#[test]
fn a_new_gear_changes_only_the_row_that_prints_its_tooth_count() {
    let (base, path) = pinned_gear_change();
    assert_gear_print(&base, &path, 0);
    assert_rows(&base, &path, &[(Changed, Some(0), Some(0))]);
}

#[test]
fn a_changed_printed_tooth_takes_precedence_over_a_move() {
    let (base, mut path) = pinned_gear_change();
    path.tiers.swap(0, 1);
    path.tier_ids.swap(0, 1);
    assert_gear_print(&base, &path, 1);
    assert_rows(
        &base,
        &path,
        &[(Changed, Some(0), Some(1)), (Moved, Some(1), Some(0))],
    );
}

#[test]
fn names_then_positions_pair_rows_when_ids_are_unrelated() {
    let mut base = brilliant();
    base.ensure_tier_ids();
    let mut path = base.clone();
    path.tiers.swap(0, 1);
    for (i, id) in path.tier_ids.iter_mut().enumerate() {
        *id = TierId(1_000 + u64::try_from(i).expect("small fixture"));
    }
    path.tiers[2].name = "Renamed".to_owned();
    path.tier_notes.insert(1, "Polish".to_owned());
    assert_rows(
        &base,
        &path,
        &[
            (Moved, Some(1), Some(0)),
            (Changed, Some(2), Some(2)),
            (Changed, Some(0), Some(1)),
        ],
    );
}

#[test]
fn a_note_alone_changes_a_row_with_identical_printed_values() {
    let base = brilliant();
    let mut path = base.clone();
    path.tier_notes.insert(2, "Polish".to_owned());
    assert_eq!(
        Printed::new(&base).flat(2).meet_instruction,
        Printed::new(&path).flat(2).meet_instruction
    );
    assert_rows(&base, &path, &[(Changed, Some(2), Some(2))]);
}

#[test]
fn an_earlier_cut_can_change_only_the_printed_meet_even_across_a_move() {
    let session = brilliant_session();
    let corner = girdle_main_corner(&session);
    let mut base = session.design;
    base.tiers[LOWER_GIRDLE].constraint = MeetConstraint::ScaleReference(corner.mast);
    let before = Printed::new(&base);
    let mut path = base.clone();
    path.tiers[PAVILION_MAIN].angle_deg -= 3.0;
    for position in [LOWER_GIRDLE, 0] {
        path.tiers.swap(LOWER_GIRDLE, position);
        path.tier_ids.swap(LOWER_GIRDLE, position);
        let after = Printed::new(&path);
        let was = before.flat(LOWER_GIRDLE);
        let now = after.flat(position);
        assert_eq!(base.tiers[LOWER_GIRDLE], path.tiers[position]);
        assert_eq!(was.mast.to_bits(), now.mast.to_bits());
        assert_ne!(was.meet_instruction, now.meet_instruction);
        let rows = sheet_change_rows(&base, &path);
        let change = rows
            .iter()
            .find(|r| r.code == now.code)
            .expect("changed print");
        assert_eq!(change.tag, Changed);
        assert_eq!(change.meets, now.meet_instruction);
        assert_eq!(change.from, before.description(LOWER_GIRDLE));
        assert_eq!(change.to, after.description(position));
    }
}

#[test]
fn a_failed_solve_or_an_unusable_success_on_either_side_hides_every_row() {
    let good = brilliant();
    let mut missing = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    missing
        .tiers
        .push(tier("A", 30.0, MeetConstraint::MeetExisting));
    assert!(missing.solve().is_err());

    let mut over = over_the_plane_cap();
    over.tier_targets.clear();
    let solved = over
        .solve()
        .expect("the plane limit returns fallback depths");
    assert!(!usable_geometry(&over, &solved));
    for unavailable in [missing, over] {
        assert_eq!(
            sheet_change_rows(&unavailable, &good),
            [] as [SheetChangeRowView; 0]
        );
        assert_eq!(
            sheet_change_rows(&good, &unavailable),
            [] as [SheetChangeRowView; 0]
        );
    }
}
