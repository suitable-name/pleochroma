//! The one sentence under the figures of the editor's card: what is drawn, open and folded,
//! in Simple and Advanced, and how long a sentence about a passing event stays.

use pleochroma_web::{
    AppModel, InspectorModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, center_points_design, file_text, open, type_pavilion_angle},
    drags::solid_tab,
    material_editor::pick_material,
};

/// The card's text element of the sentence.
const NOTE: &str = "FigureNote::note_text";
const NO_STONE: &str = "This design gives no stone, so there are no figures.";
const RESCORED: &str = "Baseline re-scored for Quartz.";
const SOLVE_FIRST: &str = "Solve the design first, then measure the tilt.";
const BASELINE_NO_STONE: &str = "The Baseline gives no stone, so there is nothing to compare with.";

/// Lets the solve and both sides' scoring jobs run.
fn score(page: &Page) {
    for _ in 0..4 {
        page.wait_ms(1500);
        page.workers().finish_solves();
    }
    page.wait_ms(300);
}

/// The message shown as a toast now.
fn toast(page: &Page) -> Option<String> {
    let app = page.ui().global::<AppModel>();
    app.get_toast_visible()
        .then(|| app.get_message().to_string())
}

/// Presses Baseline > Measure Tilt and waits past the grace an unsolved design has.
fn measure_tilt(page: &Page) {
    page.click_control("Baseline");
    page.click_control("Measure Tilt");
    page.wait_ms(1500);
}

/// The rows the card draws for Brilliance, as a screen reader hears them.
fn brilliance(page: &Page) -> Vec<String> {
    page.labels()
        .into_iter()
        .filter(|label| label.starts_with("Brilliance "))
        .collect()
}

/// The design with its rough lifted above the table: it solves, and encloses no solid. It
/// has a girdle width, which gives no millimeter scale without a solid.
fn no_solid() -> String {
    let mut design = center_points_design(41.0);
    design.girdle_diameter_mm = Some(7.0);
    let solved = design.solve().expect("the design solves");
    design.preform_y_offset = solved[0].mast + design.preform.depth;
    file_text(&design)
}

/// A design without a solid says why its figures are dashes, open and folded, in Simple and in
/// Advanced, and a good design takes the sentence away. Fails when the card draws no sentence,
/// when the folded card hides the reason, when Simple drops it, or when the card talks about
/// the Baseline of a design that is its own Baseline.
#[test]
fn a_design_without_a_solid_says_why_open_and_folded() {
    Browser::new().page(|page| {
        page.resize(1600, 1600);
        open(page, &no_solid());
        solid_tab(page);
        score(page);
        assert_eq!(page.text_of(NOTE), NO_STONE, "Simple, open");
        page.click_control("Fold Figures");
        page.wait_ms(300);
        assert_eq!(page.text_of(NOTE), NO_STONE, "Simple, folded");

        page.click("Advanced Interface");
        page.wait_ms(300);
        assert_eq!(page.text_of(NOTE), NO_STONE, "Advanced, folded");
        page.click_control("Show Figures");
        page.wait_ms(300);
        assert_eq!(page.text_of(NOTE), NO_STONE, "Advanced, open");

        open(page, &center_points(41.0));
        score(page);
        assert!(!page.has_id(NOTE), "a design with a solid has figures");
    });
}

/// Opened without a solid and then repaired, the design shows its figures although its
/// Baseline has none: without changes, under FIGURES, with the reason in Advanced only. Fails
/// when the card keeps its dashes, claims a change or a comparison, or talks about the
/// Baseline in Simple.
#[test]
fn a_repaired_design_shows_its_figures_beside_a_baseline_without_a_stone() {
    Browser::new().page(|page| {
        page.resize(1600, 1600);
        page.click("Advanced Interface");
        open(page, &no_solid());
        solid_tab(page);
        score(page);
        assert!(
            brilliance(page).is_empty(),
            "control: no figures without a solid"
        );

        // A stone that gives no solid has no millimeter scale, so the offset cannot be typed
        // back: a rough deep enough to reach down through the stone repairs it instead.
        let inspector = page.ui().global::<InspectorModel>();
        // The offset is the girdle's mast plus the old depth (4.4): half the new depth has to
        // be more than that.
        inspector.set_preform_depth("12".into());
        inspector.invoke_apply_preform();
        page.settle();
        score(page);

        assert_eq!(page.text_of(NOTE), BASELINE_NO_STONE);
        assert!(page.has("FIGURES") && !page.has("VS BASELINE"));
        let rows = brilliance(page);
        assert!(!rows.is_empty(), "the design's figures are drawn");
        assert!(rows.iter().all(|row| !row.contains("change")), "{rows:?}");

        page.click("Simple Interface");
        page.wait_ms(300);
        assert!(!page.has_id(NOTE), "Simple shows no Baseline");
        assert!(page.has("FACE-UP"));
        assert!(!brilliance(page).is_empty(), "and keeps the figures");
    });
}

/// After a change of material the card says the Baseline was re-scored, in Advanced only, and
/// the sentence goes after six seconds. Fails when nothing is drawn, when Simple talks about
/// the Baseline, or when the sentence stays.
#[test]
fn the_re_scored_baseline_is_said_for_a_while_and_never_in_simple() {
    Browser::new().page(|page| {
        page.resize(1600, 1600);
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        score(page);
        pick_material(page, "Quartz");
        solid_tab(page);
        for _ in 0..30 {
            page.wait_ms(200);
            page.workers().finish_solves();
            if page.has_id(NOTE) {
                break;
            }
        }
        assert_eq!(page.text_of(NOTE), RESCORED);

        page.click("Simple Interface");
        page.wait_ms(200);
        assert!(!page.has_id(NOTE), "Simple shows no Baseline");
        page.click("Advanced Interface");
        page.wait_ms(200);
        assert_eq!(
            page.text_of(NOTE),
            RESCORED,
            "control: still within its time"
        );

        page.wait_ms(6500);
        assert!(!page.has_id(NOTE), "a passing event does not stay");
    });
}

/// Measure Tilt on an unsolved design answers on the card and as a message, also while the
/// card is folded, and the card's sentence goes after six seconds. Fails when the press does
/// nothing a person can see, or when the sentence stays.
#[test]
fn measure_tilt_on_an_unsolved_design_is_answered() {
    Browser::new().page(|page| {
        page.resize(1600, 1600);
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        solid_tab(page);
        score(page);
        page.ui()
            .global::<TierTableModel>()
            .invoke_set_auto_solve_budget_ms(0);
        page.settle();
        type_pavilion_angle(page, "43");
        // With auto-solve off the edit stays unsolved: the Solid view's own request for
        // masts, which no Worker runs here, is not the design's solve.

        measure_tilt(page);
        assert_eq!(page.text_of(NOTE), SOLVE_FIRST);
        assert_eq!(
            toast(page).as_deref(),
            Some(SOLVE_FIRST),
            "and as a message"
        );
        page.wait_ms(6500);
        assert!(!page.has_id(NOTE), "the sentence does not stay");
        assert_eq!(toast(page), None, "control: the message is gone too");

        // Folded with figures shown, the card keeps to its line; the message answers.
        page.click_control("Fold Figures");
        page.wait_ms(300);
        measure_tilt(page);
        assert!(!page.has_id(NOTE));
        assert_eq!(toast(page).as_deref(), Some(SOLVE_FIRST));
    });
}
