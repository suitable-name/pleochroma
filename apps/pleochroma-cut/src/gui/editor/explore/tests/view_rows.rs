//! The mapping of the view types of the Paths window onto its Slint rows.

use super::super::rows::{
    badge, card, chip, direction_of, figure_row, sheet_row, step_row, tried_row,
};
use pleochroma_editor::{
    explore_view::{
        BadgeTone, BadgeView, CardView, ChipView, FigureRowView, SheetChangeRowView,
        SheetChangeTag, StepRowView, TriedRowView,
    },
    live_deltas::DeltaTone,
};

#[test]
fn a_chip_keeps_its_strings_and_reads_its_arrow_off_the_change() {
    let view = ChipView {
        label: "Center reflection".to_owned(),
        value: "6 %".to_owned(),
        change: "\u{2212}21".to_owned(),
        text: "Center reflection 6 % \u{2212}21".to_owned(),
        tone: DeltaTone::Better,
        tooltip: "t".to_owned(),
    };
    let mapped = chip(&view);
    assert_eq!(mapped.text.as_str(), "Center reflection 6 % \u{2212}21");
    assert_eq!(mapped.tone, 1);
    assert_eq!(mapped.direction, -1);
    assert_eq!(direction_of("+0.4"), 1);
    assert_eq!(direction_of("same"), 0);
    assert_eq!(direction_of(""), 0);
}

#[test]
fn a_badge_carries_its_tone_code() {
    let mapped = badge(&BadgeView {
        text: "Meet-point".to_owned(),
        tone: BadgeTone::Good,
        tooltip: String::new(),
    });
    assert_eq!(mapped.text.as_str(), "Meet-point");
    assert_eq!(mapped.tone, 1);
}

#[test]
fn a_card_maps_field_by_field() {
    let view = CardView {
        id: 4,
        title: "Culet facets".to_owned(),
        addresses: "Addresses: x".to_owned(),
        sentence: "Adds facets.".to_owned(),
        status_line: "Cuts to meet points.".to_owned(),
        badges: vec![BadgeView {
            text: "+5 facets".to_owned(),
            tone: BadgeTone::Warning,
            tooltip: String::new(),
        }],
        chips: Vec::new(),
        angles_only: true,
        has_warning: true,
        rocked_axis: 2,
        rocked_tilt_deg: -10,
        steps: 3,
    };
    let mapped = card(&view);
    assert_eq!(mapped.id, 4);
    assert_eq!(mapped.title.as_str(), "Culet facets");
    assert!(mapped.angles_only && mapped.has_warning);
    assert_eq!(mapped.rocked_tilt_deg, -10);
    assert_eq!(mapped.steps, 3);
    assert_eq!(slint::Model::row_count(&mapped.badges), 1);
}

#[test]
fn a_step_row_maps_number_phrase_chips_and_last() {
    let chip_view = ChipView {
        label: "Brilliance".to_owned(),
        value: "84.1".to_owned(),
        change: "\u{2212}0.8".to_owned(),
        text: "Brilliance 84.1 \u{2212}0.8".to_owned(),
        tone: DeltaTone::Worse,
        tooltip: String::new(),
    };
    let view = StepRowView {
        number: 2,
        phrase: "Smaller table".to_owned(),
        chips: vec![chip_view],
        last: true,
    };
    let mapped = step_row(&view);
    assert_eq!(mapped.number, 2);
    assert_eq!(mapped.phrase.as_str(), "Smaller table");
    assert!(mapped.last);
    assert_eq!(slint::Model::row_count(&mapped.chips), 1);
    let first = slint::Model::row_data(&mapped.chips, 0).expect("one chip");
    assert_eq!((first.tone, first.direction), (2, -1));
    let open = step_row(&StepRowView {
        number: 1,
        phrase: "Culet facets".to_owned(),
        chips: Vec::new(),
        last: false,
    });
    assert!(!open.last);
    assert_eq!(slint::Model::row_count(&open.chips), 0);
}

#[test]
fn the_detail_rows_map_field_by_field() {
    let row = figure_row(&FigureRowView {
        label: "Brilliance".to_owned(),
        base: "80.0".to_owned(),
        path: "79.2".to_owned(),
        change: "\u{2212}0.8".to_owned(),
        tone: DeltaTone::Worse,
        tooltip: String::new(),
    });
    assert_eq!((row.label.as_str(), row.tone), ("Brilliance", 2));
    let sheet = sheet_row(&SheetChangeRowView {
        tag: SheetChangeTag::Changed,
        order: 3,
        code: "P4".to_owned(),
        name: "Pavilion".to_owned(),
        from: "40.75\u{b0} 0-48".to_owned(),
        to: "41.00\u{b0} 0-48".to_owned(),
        meets: "Meet P1-2".to_owned(),
    });
    assert_eq!(
        (sheet.tag.as_str(), sheet.order, sheet.code.as_str()),
        ("Changed", 3, "P4")
    );
    assert_eq!(
        (sheet.from.as_str(), sheet.to.as_str(), sheet.meets.as_str()),
        (
            "40.75\u{b0} 0-\u{200b}48",
            "41.00\u{b0} 0-\u{200b}48",
            "Meet P1-2"
        )
    );
    for (tag, label) in [
        (SheetChangeTag::New, "New"),
        (SheetChangeTag::Changed, "Changed"),
        (SheetChangeTag::Moved, "Moved"),
        (SheetChangeTag::Removed, "Removed"),
    ] {
        let row = sheet_row(&SheetChangeRowView {
            tag,
            order: 3,
            code: "P4".to_owned(),
            name: "Pavilion".to_owned(),
            from: String::new(),
            to: String::new(),
            meets: String::new(),
        });
        assert_eq!(row.tag.as_str(), label);
    }
    let tried = tried_row(&TriedRowView {
        family: "Girdle facets".to_owned(),
        tried: false,
        text: "not tried, Keep the Outline is on".to_owned(),
    });
    assert!(!tried.tried);
}
