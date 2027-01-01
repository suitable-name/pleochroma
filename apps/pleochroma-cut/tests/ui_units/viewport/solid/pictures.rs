//! Which picture the viewport draws, and how it shows one that is older than the design.

use crate::viewport::picture;
use pleochroma_cut_ui_units::{
    EditorModel, EditorTierItem, ElementHandle, SolidPreviewModel, SolidViewportUnit, ViewportModel,
    exists, find_id, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, ModelRc, VecModel};

const SOLID: &str = "SolidViewportLayers::solid-image";
const DIAGRAM: &str = "SolidViewportLayers::diagram-picture";

/// The picture of `mode` of a design with one tier.
fn one_tier(mode: i32) -> SolidViewportUnit {
    let ui = picture(mode);
    ui.global::<EditorModel>()
        .set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
    pump(0);
    ui
}

fn opacity(ui: &SolidViewportUnit, id: &str) -> f32 {
    find_id(ui, id).computed_opacity()
}

fn placeholder(ui: &SolidViewportUnit) -> String {
    find_id(ui, "SolidViewportLayers::placeholder_text")
        .accessible_label()
        .expect("the placeholder says something")
        .to_string()
}

#[test]
fn an_outdated_picture_is_dimmed_and_an_empty_one_says_why() {
    on_ui_thread(|| {
        for (mode, id) in [(0, SOLID), (3, DIAGRAM)] {
            let ui = one_tier(mode);
            let preview = ui.global::<SolidPreviewModel>();
            preview.set_has_solid(true);
            preview.set_image_current(true);
            preview.set_has_diagram(true);
            pump(0);
            assert!((opacity(&ui, id) - 1.0).abs() < 1e-6, "mode {mode}: current");
            preview.set_picture_outdated(true);
            pump(0);
            assert!((opacity(&ui, id) - 0.5).abs() < 1e-6, "mode {mode}: outdated");
        }

        let ui = one_tier(0);
        let preview = ui.global::<SolidPreviewModel>();
        assert_eq!(placeholder(&ui), "Solve to preview");
        preview.set_picture_outdated(true);
        pump(0);
        assert_eq!(placeholder(&ui), "This design could not be drawn");

        let ui = picture(0);
        ui.global::<SolidPreviewModel>().set_picture_outdated(true);
        pump(0);
        assert_eq!(
            placeholder(&ui),
            "Nothing to show yet. Open a design from the library, or choose New Design... or Open... in the File menu."
        );
    });
}

#[test]
fn the_solid_view_waits_for_its_picture_behind_the_diagram() {
    on_ui_thread(|| {
        // View mode, has a solid, the image is current, has a diagram, the Solid image, the
        // Diagram image.
        let rows = [
            (0, true, true, true, true, false),
            (0, true, false, true, false, true),
            (0, true, false, false, false, false),
            (0, false, false, true, false, false),
            (3, true, false, true, false, true),
            (3, true, true, true, false, true),
        ];
        for (mode, solid, current, diagram, solid_shown, diagram_shown) in rows {
            let ui = one_tier(mode);
            let preview = ui.global::<SolidPreviewModel>();
            preview.set_has_solid(solid);
            preview.set_image_current(current);
            preview.set_has_diagram(diagram);
            pump(0);
            let row = format!("mode {mode}, {solid}, {current}, {diagram}");
            let count = |id| ElementHandle::find_by_element_id(&ui, id).count();
            assert_eq!(count(SOLID) > 0, solid_shown, "{row}: solid");
            assert_eq!(count(DIAGRAM) > 0, diagram_shown, "{row}: diagram");
            if diagram_shown {
                let size = find_id(&ui, DIAGRAM).size();
                assert!((size.width - 1000.0).abs() < 0.5, "{row}: {}", size.width);
                assert!((size.height - 700.0).abs() < 0.5, "{row}: {}", size.height);
            }
        }
    });
}

#[test]
fn the_cut_in_a_combined_view_waits_for_a_current_picture() {
    on_ui_thread(|| {
        const NOTE: &str = "Showing the flat preview while the render catches up with the cut";
        for current in [true, false] {
            let ui = one_tier(2);
            let preview = ui.global::<SolidPreviewModel>();
            preview.set_tier_cutoff(1);
            preview.set_trace_matches_solid(false);
            preview.set_has_solid(true);
            preview.set_image_current(current);
            ui.global::<ViewportModel>().set_has_render(true);
            pump(0);
            assert_eq!(exists(&ui, NOTE), current, "current {current}");
        }
    });
}
