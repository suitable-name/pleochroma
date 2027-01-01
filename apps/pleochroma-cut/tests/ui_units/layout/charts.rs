//! The Angle Sweep's table, the Optimize tab's candidate card, the shader cache card, the
//! Physics color section and its Fermi chart on their real layouts.

mod fermi;
mod ri_chart;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ChromophorePickerUnit, ElementHandle,
    OptimizeCandidateRow, OptimizeCardUnit, PhysicsAddOption, PhysicsRow, PhysicsTreatment, PhysicscolorModel, PopupPlace,
    ShaderCacheCardUnit, ShaderCacheModel, SweepCellItem, SweepColumnItem, SweepModel,
    SweepRowItem, SweepTableUnit, click, element_holds_keyboard, exists, find, holds_focus, keys,
    on_ui_thread, pump,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

use crate::{keyboard_step::answer_steps, support::answer_hex};
use pleochroma_cut_ui_units::{RiChartModel, RiChartUnit, find_id};

/// The strip under the RI chart's ticks is as high as the model's label rows.
#[test]
fn the_plot_reserves_the_rows_that_rust_fills() {
    on_ui_thread(|| {
        let ui = RiChartUnit::new().expect("the unit is built");
        pump(0);
        assert_eq!(ui.global::<RiChartModel>().get_label_rows(), 4);
        let strip = find_id(&ui, "RiChartPlot::ticks-strip");
        assert!((strip.size().height - 60.0).abs() < 0.5);
    });
}

/// Ten columns "F0" to "F9" and one row with a figure in each.
fn ten_figures(model: &SweepModel<'_>) {
    let columns: Vec<SweepColumnItem> = (0..10)
        .map(|series| SweepColumnItem {
            title: SharedString::from(format!("F{series}")),
            series,
            shown: true,
        })
        .collect();
    model.set_columns(ModelRc::new(VecModel::from(columns)));
    let cells: Vec<SweepCellItem> = (0..10)
        .map(|_| SweepCellItem {
            text: "10.00".into(),
            best: false,
        })
        .collect();
    model.set_rows(ModelRc::new(VecModel::from(vec![SweepRowItem {
        angle: "41.00".into(),
        cells: ModelRc::new(VecModel::from(cells)),
        ..SweepRowItem::default()
    }])));
}

#[test]
fn ten_figures_make_the_table_wider_than_a_small_dialog() {
    on_ui_thread(|| {
        let ui = SweepTableUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 600.0, 240.0);
        ten_figures(&ui.global::<SweepModel>());
        pump(0);
        assert!(ui.get_table_width() > 600.0, "{}", ui.get_table_width());
        assert!(!exists(&ui, "Notes"), "the view clips the notes");
        let first = find(&ui, AccessibleRole::Text, "F0").size().width;
        assert!(first >= 48.0, "{first}");

        pleochroma_cut_ui_units::resize!(ui, 1400.0, 240.0);
        pump(0);
        assert!(
            (ui.get_table_width() - 1400.0).abs() < 0.5,
            "{}",
            ui.get_table_width()
        );
        let notes = find(&ui, AccessibleRole::Text, "Notes");
        let right = notes.absolute_position().x + notes.size().width;
        assert!(right <= 1400.0, "{right}");
    });
}

#[test]
fn the_path_traced_bar_fills_its_track_while_it_pulses() {
    on_ui_thread(|| {
        let ui = ShaderCacheCardUnit::new().expect("the unit is built");
        let model = ui.global::<ShaderCacheModel>();
        // The Ray-Traced row first, then the Path-Traced one.
        let widths = || -> Vec<f32> {
            ElementHandle::find_by_element_id(&ui, "CacheRow::fill")
                .map(|fill| fill.size().width)
                .collect()
        };

        model.set_path_busy(true);
        pump(0);
        assert_eq!(widths(), [0.0, 312.0]);

        model.set_path_busy(false);
        model.set_path_fraction(0.5);
        pump(0);
        assert_eq!(widths(), [0.0, 156.0]);
    });
}

/// A card with every chip: all figures better than the start, the look changed, a tone.
fn full_card(rank: &str) -> OptimizeCandidateRow {
    OptimizeCandidateRow {
        rank: rank.into(),
        changed: "3".into(),
        score: "100.0".into(),
        brilliance: "100.0 %".into(),
        windowing: "12.3 %".into(),
        extinction: "12.3 %".into(),
        yield_loss: "12.3 %".into(),
        tone: "L* 62.3".into(),
        score_dir: 1,
        brilliance_dir: 1,
        windowing_dir: 1,
        extinction_dir: 1,
        yield_dir: 1,
        tone_dir: 1,
        has_tone: true,
        look_state: 2,
        look_label: "Look changed".into(),
        ..OptimizeCandidateRow::default()
    }
}

/// The labels of the chips of `full_card`, in the order the card shows them.
const ALL_CHIPS: [&str; 7] = [
    "Score 100.0, better",
    "Look changed",
    "Bril. 100.0 %, better",
    "Wind. 12.3 %, better",
    "Ext. 12.3 %, better",
    "Yield 12.3 %, better",
    "Tone L* 62.3, better",
];

/// The left edge, top edge and right edge of each chip named in `labels`.
fn chip_edges(ui: &OptimizeCardUnit, labels: &[&str]) -> Vec<(f32, f32, f32)> {
    labels
        .iter()
        .map(|label| {
            let chip = find(ui, AccessibleRole::Text, label);
            let at = chip.absolute_position();
            (at.x, at.y, at.x + chip.size().width)
        })
        .collect()
}

/// The width the chips need on one line, measured in a card wide enough for it.
fn one_line_width(ui: &OptimizeCardUnit, labels: &[&str]) -> f32 {
    ui.set_card_width(3000.0);
    pump(0);
    let edges = chip_edges(ui, labels);
    let top = edges[0].1;
    assert!(
        edges.iter().all(|edge| (edge.1 - top).abs() < 0.5),
        "{edges:?}"
    );
    edges[edges.len() - 1].2 - edges[0].0
}

/// Asserts that the chips stand in one line at this card width, in a card 64 px high.
fn assert_one_line(ui: &OptimizeCardUnit, name: &str, labels: &[&str], width: f32) {
    ui.set_card_width(width);
    pump(0);
    let edges = chip_edges(ui, labels);
    assert!(
        edges.iter().all(|edge| (edge.1 - edges[0].1).abs() < 0.5),
        "{width}: {edges:?}"
    );
    let card = find(ui, AccessibleRole::ListItem, name);
    assert!((card.size().height - 64.0).abs() < 0.5);
}

/// Asserts the two lines of a full card at `width`: the first four chips, then the last three
/// 23 px lower from the left edge of the first, all inside the card and none over another.
fn assert_two_lines(ui: &OptimizeCardUnit, width: f32) {
    ui.set_card_width(width);
    pump(0);
    let edges = chip_edges(ui, &ALL_CHIPS);
    let (left, top, _) = edges[0];
    for (index, edge) in edges.iter().enumerate() {
        let wanted = if index < 4 { top } else { top + 23.0 };
        assert!((edge.1 - wanted).abs() < 0.5, "{width}: {edges:?}");
        assert!(edge.2 <= width + 0.5, "{width}: {edges:?}");
        for other in edges.iter().skip(index + 1) {
            let apart = (edge.1 - other.1).abs() > 17.5
                || edge.2 <= other.0 + 0.5
                || other.2 <= edge.0 + 0.5;
            assert!(apart, "{width}: {edges:?}");
        }
    }
    assert!((edges[4].0 - left).abs() < 0.5, "{width}: {edges:?}");
    let card = find(ui, AccessibleRole::ListItem, "Candidate 1, score 100.0");
    assert!((card.size().height - 87.0).abs() < 0.5);
}

#[test]
fn a_card_wraps_its_figures_when_one_line_does_not_hold_them() {
    on_ui_thread(|| {
        let ui = OptimizeCardUnit::new().expect("the unit is built");
        ui.set_item(full_card("1"));
        let need = one_line_width(&ui, &ALL_CHIPS);
        let name = "Candidate 1, score 100.0";
        assert_one_line(&ui, name, &ALL_CHIPS, 3000.0);
        assert_one_line(&ui, name, &ALL_CHIPS, need + 56.0);
        assert_two_lines(&ui, need + 55.0);
        assert_two_lines(&ui, (need + 56.0) * 0.6);
    });
}

#[test]
fn a_card_without_look_and_tone_needs_less_room() {
    on_ui_thread(|| {
        let ui = OptimizeCardUnit::new().expect("the unit is built");
        ui.set_item(full_card("1"));
        let with_all = one_line_width(&ui, &ALL_CHIPS);
        let labels = [
            ALL_CHIPS[0],
            ALL_CHIPS[2],
            ALL_CHIPS[3],
            ALL_CHIPS[4],
            ALL_CHIPS[5],
        ];
        for (rank, name, frame) in [
            ("1", "Candidate 1, score 100.0", 56.0),
            ("Start", "Starting Stone, score 100.0", 74.0),
        ] {
            ui.set_item(OptimizeCandidateRow {
                look_state: 0,
                has_tone: false,
                ..full_card(rank)
            });
            let need = one_line_width(&ui, &labels);
            assert!(need < with_all, "{need} {with_all}");
            assert!(!exists(&ui, "Look changed"));
            assert!(!exists(&ui, "Tone L* 62.3, better"));
            assert_one_line(&ui, name, &labels, need + frame);
        }
    });
}

/// A candidate whose figures are those of the spoken rows below.
fn spoken_card(rank: &str, changed: &str, look: i32, tone: Option<&str>) -> OptimizeCandidateRow {
    let look_label = match look {
        1 => "Look kept",
        2 => "Look changed",
        _ => "",
    };
    OptimizeCandidateRow {
        rank: rank.into(),
        changed: changed.into(),
        score: "71.0".into(),
        windowing: "3.1 %".into(),
        brilliance: "71.2 %".into(),
        extinction: "9.4 %".into(),
        yield_loss: "61.0 %".into(),
        look_state: look,
        look_label: look_label.into(),
        has_tone: tone.is_some(),
        tone: tone.unwrap_or_default().into(),
        ..OptimizeCandidateRow::default()
    }
}

#[test]
fn a_candidate_card_is_spoken_as_it_is_drawn() {
    const FIGURES: &str =
        "Windowing 3.1 %, brilliance 71.2 %, extinction 9.4 %, yield loss 61.0 %";
    on_ui_thread(|| {
        let ui = OptimizeCardUnit::new().expect("the unit is built");
        let rows = [
            (
                spoken_card("1", "1", 1, Some("L* 62.3")),
                "Candidate 1, score 71.0",
                format!("1 tier changed. Look kept. {FIGURES}, tone L* 62.3."),
            ),
            (
                spoken_card("2", "3", 0, None),
                "Candidate 2, score 71.0",
                format!("3 tiers changed. {FIGURES}."),
            ),
            (
                spoken_card("3", "0", 2, None),
                "Candidate 3, score 71.0",
                format!("0 tiers changed. Look changed. {FIGURES}."),
            ),
            (
                spoken_card("Start", "", 0, Some("L* 60.0")),
                "Starting Stone, score 71.0",
                format!("The stone as it is now. {FIGURES}, tone L* 60.0."),
            ),
        ];
        for (item, name, wanted) in rows {
            ui.set_item(item);
            pump(0);
            let card = find(&ui, AccessibleRole::ListItem, name);
            assert_eq!(
                card.accessible_description().as_deref(),
                Some(wanted.as_str())
            );
            assert!(!exists(&ui, "1 tier changed"), "the drawn phrase is silent");
            assert!(exists(&ui, "Score 71.0, about the same"), "a chip keeps its name");
        }
    });
}

#[test]
fn a_card_that_cannot_be_picked_says_so_and_answers_nobody() {
    on_ui_thread(|| {
        let ui = OptimizeCardUnit::new().expect("the unit is built");
        ui.set_item(spoken_card("1", "1", 1, Some("L* 62.3")));
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        ui.on_picked(move || sink(()));
        pump(0);
        let card = || find(&ui, AccessibleRole::ListItem, "Candidate 1, score 71.0");
        let press_both_ways = || {
            click(&card());
            pump(600);
            card().invoke_accessible_default_action();
            pump(600);
        };

        assert_eq!(card().accessible_enabled(), Some(true));
        press_both_ways();
        assert_eq!(calls.take().len(), 2);

        ui.set_active(false);
        pump(0);
        assert_eq!(card().accessible_enabled(), Some(false));
        press_both_ways();
        assert_eq!(calls.take().len(), 0);

        ui.set_active(true);
        pump(0);
        card().invoke_accessible_default_action();
        assert_eq!(calls.take().len(), 1);

        ui.set_item(spoken_card("Start", "", 0, None));
        ui.set_active(false);
        pump(0);
        find(&ui, AccessibleRole::ListItem, "Starting Stone, score 71.0")
            .invoke_accessible_default_action();
        assert_eq!(calls.take().len(), 0);
    });
}

/// The Physics section in a window of 720 by 1600 px, its menus stepping as in the app.
fn picker_unit() -> ChromophorePickerUnit {
    let ui = ChromophorePickerUnit::new().expect("the unit is built");
    answer_steps(&ui);
    pleochroma_cut_ui_units::resize!(ui, 720.0, 1600.0);
    pump(0);
    ui
}

/// The controls with the role of a button and this name, in the order of the section.
fn buttons(ui: &ChromophorePickerUnit, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .collect()
}

fn button(ui: &ChromophorePickerUnit, label: &str) -> ElementHandle {
    buttons(ui, label)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("no button {label}"))
}

fn first_labelled(ui: &ChromophorePickerUnit, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("nothing is labelled {label}"))
}

fn right_edge(element: &ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

fn recipe_row(id: &str, label: &str, locked: bool, tier: &str) -> PhysicsRow {
    PhysicsRow {
        id: id.into(),
        label: label.into(),
        amount_text: "0.50 wt%".into(),
        slider: 0.4,
        fraction: 0.7,
        fraction_text: "70 %".into(),
        locked,
        estimated: true,
        confidence: "medium".into(),
        tier: tier.into(),
        sources: "GRR".into(),
    }
}

fn set_recipe(ui: &ChromophorePickerUnit, rows: Vec<PhysicsRow>) {
    ui.global::<PhysicscolorModel>()
        .set_rows(ModelRc::new(VecModel::from(rows)));
    pump(0);
}

/// The lock chip, Sources and the remove button of the row named `label` share a line inside
/// 388 px, and the slider stands under them over the whole width.
fn assert_row_fits(ui: &ChromophorePickerUnit, label: &str, lock: &str) {
    let line = [
        button(ui, lock),
        button(ui, "Sources"),
        button(ui, &format!("Remove {label} from the recipe")),
    ];
    let slider = first_labelled(ui, &format!("Amount of {label}"));
    for element in line.iter().chain([&slider]) {
        assert!(right_edge(element) <= 388.5, "{label}: {}", right_edge(element));
    }
    for pair in line.windows(2) {
        assert!(right_edge(&pair[0]) <= pair[1].absolute_position().x + 0.5, "{label}");
        let apart = (pair[0].absolute_position().y - pair[1].absolute_position().y).abs();
        assert!(apart < 8.0, "{label}: {apart}");
    }
    let under = line[2].absolute_position().y + line[2].size().height;
    assert!(slider.absolute_position().y >= under - 0.5, "{label}");
    assert!(slider.absolute_position().x.abs() < 0.5, "{label}");
    assert!(slider.size().width >= 380.0, "{}", slider.size().width);
}

#[test]
fn every_control_of_a_recipe_row_lies_inside_the_section() {
    on_ui_thread(|| {
        let ui = picker_unit();
        let model = ui.global::<PhysicscolorModel>();
        model.set_view_fractions(false);
        let iron = "Iron (Fe3+)";
        let rows = |label: &str, tier: &str| {
            vec![
                recipe_row("Fe", label, true, tier),
                recipe_row("Ti", "Titanium (Ti4+)", false, tier),
            ]
        };
        set_recipe(&ui, rows(iron, "Estimated"));
        assert_row_fits(&ui, iron, "Locked");

        let note = "Estimated - treat the strength as approximate";
        assert_eq!(ElementHandle::find_by_accessible_label(&ui, note).count(), 2);
        let note = first_labelled(&ui, note);
        let slider = first_labelled(&ui, "Amount of Iron (Fe3+)");
        assert!(note.absolute_position().y >= slider.absolute_position().y + slider.size().height - 0.5);
        let second = button(&ui, "Remove Titanium (Ti4+) from the recipe");
        assert!(second.absolute_position().y >= note.absolute_position().y + note.size().height - 0.5);
        assert!(right_edge(&button(&ui, "Lock")) <= 388.5);

        model.set_view_fractions(true);
        pump(0);
        assert_row_fits(&ui, iron, "Locked");

        let long = "L".repeat(60);
        set_recipe(&ui, rows(&long, ""));
        assert_row_fits(&ui, &long, "Locked");
        let note = "estimated data (medium) - treat the strength as approximate";
        assert_eq!(ElementHandle::find_by_accessible_label(&ui, note).count(), 2);
        assert!(!exists(&ui, "Estimated - treat the strength as approximate"));
    });
}

fn set_treatments(ui: &ChromophorePickerUnit, names: &[(&str, &str)]) {
    let treatments: Vec<PhysicsTreatment> = names
        .iter()
        .map(|&(id, name)| PhysicsTreatment {
            id: id.into(),
            name: name.into(),
            conditions: "".into(),
            active: false,
        })
        .collect();
    ui.global::<PhysicscolorModel>()
        .set_treatments(ModelRc::new(VecModel::from(treatments)));
    pump(0);
}

#[test]
fn each_treatment_has_a_line_of_its_own() {
    const NAMES: [(&str, &str); 3] = [
        ("reduce", "Reducing anneal (H2, 1400\u{b0}C)"),
        ("oxidize", "Oxidizing anneal (O2, 1600\u{b0}C)"),
        ("beryllium", "Beryllium diffusion (O2, 1800\u{b0}C)"),
    ];
    on_ui_thread(|| {
        let ui = picker_unit();
        let calls = Calls::<(SharedString, bool)>::default();
        let sink = calls.sink();
        ui.global::<PhysicscolorModel>()
            .on_treatment_toggled(move |id, on| sink((id, on)));
        set_treatments(&ui, &NAMES);
        assert!(exists(&ui, "Treatments:"));
        let chips: Vec<ElementHandle> = NAMES.iter().map(|&(_, name)| button(&ui, name)).collect();
        for pair in chips.windows(2) {
            let step = pair[1].absolute_position().y - pair[0].absolute_position().y;
            assert!(step >= 22.0, "{step}");
        }
        for chip in &chips {
            assert!(right_edge(chip) <= 388.5, "{}", right_edge(chip));
        }
        click(&chips[1]);
        assert_eq!(calls.take(), [(SharedString::from("oxidize"), true)]);

        set_treatments(&ui, &[]);
        assert!(!exists(&ui, "Treatments:"));
    });
}

#[test]
fn a_chip_that_has_no_room_ends_inside_itself() {
    on_ui_thread(|| {
        let ui = picker_unit();
        let name = "t".repeat(60);
        set_treatments(&ui, &[("long", name.as_str())]);
        let chip = button(&ui, &name);
        assert!(right_edge(&chip) <= 388.5, "{}", right_edge(&chip));

        ui.set_room(700.0);
        pump(0);
        let width = button(&ui, &name).size().width;
        assert!((width - 616.0).abs() < 0.5, "{width}");
    });
}

#[test]
fn the_atmosphere_choices_stand_below_their_caption() {
    on_ui_thread(|| {
        let ui = picker_unit();
        ui.set_room(560.0);
        let model = ui.global::<PhysicscolorModel>();
        model.set_growth_available(true);
        model.set_growth_on(true);
        pump(0);
        let caption = first_labelled(&ui, "Atmosphere:");
        let first = button(&ui, "Reducing").absolute_position();
        assert!(first.x.abs() < 0.5, "{}", first.x);
        assert!(first.y >= caption.absolute_position().y + caption.size().height - 0.5);
        let last = button(&ui, "Strongly Oxidizing").absolute_position();
        assert!((last.y - first.y).abs() < 0.5);

        let growth = first_labelled(&ui, "Growth:").absolute_position();
        let melt = button(&ui, "Melt").absolute_position();
        assert!((melt.y - growth.y).abs() < 8.0);
        assert!((melt.x - 84.0).abs() < 0.5, "{}", melt.x);
    });
}

fn set_add_options(ui: &ChromophorePickerUnit, count: usize, off: &[usize]) {
    let options: Vec<PhysicsAddOption> = (1..=count)
        .map(|number| {
            let enabled = !off.contains(&number);
            PhysicsAddOption {
                id: format!("e{number}").into(),
                label: format!("El {number}").into(),
                enabled,
                reason: if enabled { "" } else { "Not in this host." }.into(),
            }
        })
        .collect();
    ui.global::<PhysicscolorModel>()
        .set_add_options(ModelRc::new(VecModel::from(options)));
    pump(0);
}

fn added(ui: &ChromophorePickerUnit) -> Calls<SharedString> {
    let calls = Calls::default();
    ui.global::<PhysicscolorModel>().on_add_item(calls.sink());
    calls
}

fn open_list(ui: &ChromophorePickerUnit) {
    pump(600);
    click(&button(ui, "+ Add"));
    pump(0);
}

#[test]
fn the_last_element_of_a_long_add_list_can_be_reached() {
    on_ui_thread(|| {
        let ui = picker_unit();
        pleochroma_cut_ui_units::resize!(ui, 720.0, 480.0);
        ui.global::<PopupPlace>().set_window_height(480.0);
        set_add_options(&ui, 15, &[5, 15]);
        let calls = added(&ui);
        ui.set_top(320.0 - button(&ui, "+ Add").absolute_position().y);
        pump(0);
        let top = button(&ui, "+ Add").absolute_position().y;
        assert!(top > 280.0 && top < 440.0, "{top}");

        open_list(&ui);
        keys(&ui, "End");
        pump(500);
        let menu = find(&ui, AccessibleRole::List, "Add an Element");
        let (menu_top, menu_end) = (
            menu.absolute_position().y,
            menu.absolute_position().y + menu.size().height,
        );
        assert!(menu_top >= -0.5 && menu_end <= 480.5, "{menu_top} {menu_end}");
        let last = find(&ui, AccessibleRole::Button, "El 14");
        let at = last.absolute_position().y;
        assert!(at >= menu_top - 0.5 && at + last.size().height <= menu_end + 0.5, "{at}");

        keys(&ui, "Return");
        pump(600);
        assert_eq!(calls.take(), [SharedString::from("e14")]);
        assert!(!exists(&ui, "El 1"));
        assert!(element_holds_keyboard(&ui, &button(&ui, "+ Add")));

        keys(&ui, "Return");
        pump(0);
        drop(find(&ui, AccessibleRole::List, "Add an Element"));
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, "Add an Element"));
        assert!(element_holds_keyboard(&ui, &button(&ui, "+ Add")));
        assert_eq!(calls.take(), [] as [SharedString; 0]);
    });
}

#[test]
fn an_entry_adds_its_element_and_closes_the_list() {
    on_ui_thread(|| {
        let ui = picker_unit();
        set_add_options(&ui, 3, &[2]);
        let calls = added(&ui);

        open_list(&ui);
        click(&find(&ui, AccessibleRole::Button, "El 1"));
        assert_eq!(calls.take(), [SharedString::from("e1")]);
        assert!(!exists(&ui, "El 1"));

        open_list(&ui);
        find(&ui, AccessibleRole::Button, "El 3").invoke_accessible_default_action();
        pump(0);
        assert_eq!(calls.take(), [SharedString::from("e3")]);
        assert!(!exists(&ui, "El 1"));

        keys(&ui, "Return");
        pump(0);
        drop(find(&ui, AccessibleRole::List, "Add an Element"));
        let off = find(&ui, AccessibleRole::Button, "El 2");
        assert_eq!(off.accessible_description().as_deref(), Some("Not in this host."));
        click(&off);
        assert_eq!(calls.take(), [] as [slint::SharedString; 0]);
        assert!(exists(&ui, "El 1"), "the list stays open");
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, "El 1"));

        open_list(&ui);
        keys(&ui, "Down");
        keys(&ui, "Space");
        pump(0);
        assert_eq!(calls.take(), [SharedString::from("e3")]);

        open_list(&ui);
        click(&find(&ui, AccessibleRole::Text, "Elements"));
        assert!(!exists(&ui, "El 1"));
        assert_eq!(calls.take(), [] as [slint::SharedString; 0]);

        keys(&ui, "Return");
        pump(0);
        drop(find(&ui, AccessibleRole::List, "Add an Element"));
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, "Add an Element"));
        assert_eq!(calls.take(), [] as [slint::SharedString; 0]);
    });
}

#[test]
fn the_path_slider_takes_its_range_from_rust() {
    on_ui_thread(|| {
        let ui = picker_unit();
        let model = ui.global::<PhysicscolorModel>();
        model.set_path_min_mm(0.5);
        model.set_path_max_mm(100.0);
        model.set_path_range_hint("From 0.5 to 100 millimeters.".into());
        model.set_reference_path_mm(45.0);
        pump(0);
        let slider = || find(&ui, AccessibleRole::Slider, "Equivalent Path in Millimeters");
        assert_eq!(slider().accessible_value_minimum(), Some(0.5));
        assert_eq!(slider().accessible_value_maximum(), Some(100.0));
        assert_eq!(slider().accessible_value().as_deref(), Some("45"));

        model.set_path_max_mm(60.0);
        pump(0);
        assert_eq!(slider().accessible_value_maximum(), Some(60.0));
    });
}

#[test]
fn an_empty_add_list_says_so() {
    const NOTHING_LEFT: &str = "Every item offered for this host is already in the recipe.";
    on_ui_thread(|| {
        let ui = picker_unit();
        let calls = added(&ui);
        open_list(&ui);
        assert!(exists(&ui, NOTHING_LEFT));
        keys(&ui, "Return");
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(calls.take(), [] as [slint::SharedString; 0]);
        assert!(!exists(&ui, NOTHING_LEFT));
    });
}

#[test]
fn the_physics_picker_returns_to_its_button() {
    on_ui_thread(|| {
        let ui = picker_unit();
        answer_hex(&ui.global::<PhysicscolorModel>());
        pump(0);
        for answer in ["Solve", "Cancel"] {
            pump(600);
            click(&button(&ui, "Pick Color..."));
            pump(0);
            click(&button(&ui, answer));
            pump(0);
            assert!(
                holds_focus(&ui, "PickSection::pick-target"),
                "{answer}"
            );
        }
    });
}

#[test]
fn the_groups_of_the_physics_section_keep_their_order_and_gaps() {
    on_ui_thread(|| {
        let ui = picker_unit();
        ui.set_room(388.0);
        set_recipe(&ui, vec![recipe_row("Fe", "Iron (Fe3+)", false, "")]);
        let model = ui.global::<PhysicscolorModel>();
        let y = |label: &str| first_labelled(&ui, label).absolute_position().y;
        model.set_growth_available(true);
        pump(0);
        let places = [
            y("Host Crystal"),
            y("Use Growth Chemistry"),
            button(&ui, "Undo").absolute_position().y,
            button(&ui, "Strength + Fractions").absolute_position().y,
            y("Strength Multiplier"),
            y("Equivalent Path in Millimeters"),
            button(&ui, "Pick Color...").absolute_position().y,
            y("Search Budget in Trial Recipes"),
        ];
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");

        model.set_growth_available(false);
        pump(0);
        let combo = first_labelled(&ui, "Host Crystal");
        let below = combo.absolute_position().y + combo.size().height;
        let gap = button(&ui, "Undo").absolute_position().y - below;
        assert!((gap - 10.0).abs() < 0.5, "{gap}");
        assert!(!exists(&ui, "Use Growth Chemistry"));
    });
}
