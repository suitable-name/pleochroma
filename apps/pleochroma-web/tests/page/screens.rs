//! Pictures of browser surfaces to look at by eye (`Page::save_picture`): those tests check
//! nothing about what a surface shows, are ignored and run on demand. The inspector's pills
//! are measured here too.

use pleochroma_web::{
    BaselineModel, DockModel, InspectorModel, ManipulateModel, PreferencesModel, SolidModel,
    TiltModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::solve::ScoredUnder;
use slint::{ComponentHandle, Model};

use crate::{
    design_lighting::map,
    designs::{center_points, open},
    drags::solid_tab,
    popover_values::{answer_view, card_figures, drive, start_with, view_figures},
    stones::{propose_quartz, sapphire_stone},
    sweep::{open_dialog, run_one, select_tier},
    sweep_refine::run_five_by_three,
};

pub const PHONE: (u32, u32) = (390, 844);
pub const WIDE: (u32, u32) = (1600, 1000);
/// Where the retarget dialog's comparison goes behind its own page, and the tilt dialog's
/// narrower layouts begin.
const MEDIUM: (u32, u32) = (780, 900);
const LONG_MAP: &str = "studio_small_two_softboxes_evening_4k.hdr";

fn at(page: &Page, size: (u32, u32), name: &str) {
    page.resize(size.0, size.1);
    page.wait_ms(400);
    page.save_picture(name);
}

fn advanced(page: &Page) {
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(false);
    page.settle();
}

/// The inspector's pills in file order: the id, the label and the tab each opens.
const PILLS: [(&str, &str, i32); 6] = [
    ("Inspector::tier_pill", "Tier", 0),
    ("Inspector::preform_pill", "Preform", 1),
    ("Inspector::stone_pill", "Stone", 5),
    ("Inspector::optimize_pill", "Optimize", 2),
    ("Inspector::instructions_pill", "Cutting Instructions", 3),
    ("Inspector::history_pill", "History", 4),
];

/// Whether the two `(x, y, width, height)` boxes share a point of their insides.
const fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 + a.2 > b.0 + 0.5 && b.0 + b.2 > a.0 + 0.5 && a.1 + a.3 > b.1 + 0.5 && b.1 + b.3 > a.1 + 0.5
}

/// The six pills stand in one row from 500 px of dock and in two rows of three below, each
/// wide enough for its words, none on another, and each opens its tab.
#[test]
fn the_six_tabs_fit_the_narrowest_dock() {
    Browser::new().page(|page| {
        advanced(page);
        page.resize(WIDE.0, WIDE.1);
        open(page, &center_points(41.0));
        for (width, two_rows) in [
            (400.0_f32, true),
            (499.0, true),
            (500.0, false),
            (820.0, false),
        ] {
            page.ui().global::<DockModel>().set_width(width);
            page.wait_ms(200);
            let boxes: Vec<_> = PILLS
                .iter()
                .map(|&(id, _, _)| page.rect_of_id(id))
                .collect();
            let first_row = boxes[0].1;
            for (at, pill) in boxes.iter().enumerate() {
                let lower = two_rows && at >= 3;
                assert_eq!(
                    (pill.1 - first_row).abs() > 1.0,
                    lower,
                    "{width}: pill {at} of {boxes:?}"
                );
                for other in &boxes[at + 1..] {
                    assert!(!overlap(*pill, *other), "{width}: {boxes:?}");
                }
                // The dock pads the inspector by 8 px on each side.
                let right = boxes[0].0 + width - 16.0;
                assert!(pill.0 + pill.2 <= right, "{width}: {boxes:?}");
            }
            for (&(id, label, tab), pill) in PILLS.iter().zip(&boxes) {
                // The words lie inside their pill: the pill is at least as wide as they are.
                let words: Vec<_> = page
                    .rects_of(label)
                    .into_iter()
                    .filter(|&found| overlap(found, *pill))
                    .collect();
                assert!(!words.is_empty(), "{width}: {label} is not drawn");
                for word in words {
                    assert!(
                        word.0 >= pill.0 - 0.5 && word.0 + word.2 <= pill.0 + pill.2 + 0.5,
                        "{width}: {label} at {word:?} leaves {pill:?}"
                    );
                }
                page.click_id(id);
                page.settle();
                assert_eq!(page.ui().global::<InspectorModel>().get_tab(), tab, "{width}");
            }
        }
    });
}

/// The figures read-out of the Render picture under a map with a long name.
#[test]
#[ignore = "writes pictures to look at; run by name with --ignored"]
fn pictures_of_the_read_out_with_a_long_map() {
    Browser::new().page(|page| {
        let card = card_figures();
        let first = start_with(page, &card, &center_points(41.0));
        let tent = ScoredUnder::Preset(first.2.preset_index);
        answer_view(page, &first, view_figures(tent, Some(16.0), 77.0));
        page.drop_file(LONG_MAP, map(1));
        let held = drive(page, &card).expect("the map's view is measured");
        let id = held.2.hdr_id.expect("the request names the map");
        answer_view(
            page,
            &held,
            view_figures(ScoredUnder::HdrMap(id), None, 77.0),
        );
        at(page, PHONE, "read_out_390");
        at(page, WIDE, "read_out_wide");
    });
}

/// The Tilt Performance dialog with real curves.
#[test]
#[ignore = "writes pictures to look at; run by name with --ignored"]
fn pictures_of_the_tilt_dialog() {
    Browser::new().page(|page| {
        advanced(page);
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        page.ui().global::<TiltModel>().invoke_toggle_dialog();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(600);
        at(page, PHONE, "tilt_dialog_390");
        at(page, MEDIUM, "tilt_dialog_780");
    });
}

/// The Angle Sweep dialog's header and legends after a One Tier and a Two Tiers run.
#[test]
#[ignore = "writes pictures to look at; run by name with --ignored"]
fn pictures_of_the_sweep_dialog() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        open(page, &center_points(41.0));
        select_tier(page, 1);
        page.wait_ms(600);
        page.workers().finish_solves();
        open_dialog(page);
        run_one(page);
        at(page, WIDE, "sweep_one_tier_wide");
        at(page, PHONE, "sweep_one_tier_390");
    });
    Browser::new().page(|page| {
        run_five_by_three(page);
        page.workers().finish_solves();
        page.wait_ms(600);
        at(page, WIDE, "sweep_two_tiers_wide");
        at(page, PHONE, "sweep_two_tiers_390");
    });
}

/// The Retarget dialog before its comparison is there, and with it embedded.
#[test]
#[ignore = "writes pictures to look at; run by name with --ignored"]
fn pictures_of_the_retarget_dialog() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        open(page, &sapphire_stone());
        page.ui()
            .global::<pleochroma_web::RetargetModel>()
            .invoke_open();
        page.wait_ms(100);
        at(page, WIDE, "retarget_without_comparison_wide");
        at(page, PHONE, "retarget_without_comparison_390");
    });
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        open(page, &sapphire_stone());
        propose_quartz(page);
        page.wait_ms(600);
        page.workers().finish_solves();
        page.wait_ms(600);
        at(page, WIDE, "retarget_with_comparison_wide");
        at(page, MEDIUM, "retarget_with_comparison_780");
        at(page, PHONE, "retarget_with_comparison_390");
        page.click_control("Comparison");
        at(page, PHONE, "retarget_comparison_page_390");
        at(page, MEDIUM, "retarget_comparison_page_780");
    });
}

/// Selects the table facet and looks at it from the top with Larger Handles on: D is hidden and
/// the hint says so.
pub fn look_at_the_table(page: &Page) {
    open(page, &center_points(41.0));
    let preferences = page.ui().global::<PreferencesModel>();
    preferences.set_large_handles(true);
    preferences.invoke_large_handles_changed(true);
    solid_tab(page);
    page.click_control("Top");
    let manipulate = page.ui().global::<ManipulateModel>();
    let rows = page
        .ui()
        .global::<pleochroma_web::TierTableModel>()
        .get_rows()
        .row_count();
    let found = (0..rows).any(|row| {
        select_tier(page, row);
        manipulate.get_hint_text().contains("D is hidden")
    });
    assert!(
        found,
        "no tier hides its depth handle when seen from the top"
    );
}

/// The table facet of [`look_at_the_table`] with its hint.
#[test]
#[ignore = "writes pictures to look at; run by name with --ignored"]
fn pictures_of_a_hidden_handle() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        look_at_the_table(page);
        at(page, WIDE, "hidden_handle_wide");
        at(page, PHONE, "hidden_handle_390");
    });
}

/// The folded figures card with a sentence about the material under it. The sentence is
/// written to the card's model.
#[test]
#[ignore = "writes pictures to look at; run by name with --ignored"]
fn pictures_of_the_folded_card_with_a_note() {
    Browser::new().page(|page| {
        advanced(page);
        page.resize(PHONE.0, PHONE.1);
        open(page, &center_points(41.0));
        solid_tab(page);
        page.wait_ms(600);
        page.workers().finish_solves();
        page.wait_ms(600);
        page.ui().global::<SolidModel>().set_figures_folded(true);
        let baseline = page.ui().global::<BaselineModel>();
        baseline.set_card_copy("".into());
        baseline.set_note_names_baseline(false);
        baseline.set_note("Choose a material for this design first: there are no figures.".into());
        page.save_picture("folded_card_note_390");
    });
}
