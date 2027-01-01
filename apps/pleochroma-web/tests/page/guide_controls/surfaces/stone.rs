//! The Stone tab and the Render panels on materials that show more of them: color variants, the
//! crystal axis presets and its handle, silk, play-of-color and the lighting stored in a design.

use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_web::{AxisCardModel, RenderModel, StoneModel, StructureCardModel, harness::Page};
use slint::{ComponentHandle, Model};

use super::{
    Group, Surface,
    data::{dismiss, press, run_jobs, shows},
    group, nothing, prepare, show_tab, show_view, surface, unfolded,
};
use crate::{
    crystal_axis::tanzanite,
    designs::{center_points_design, file_text, open},
};

/// The inspector's Stone tab.
const STONE: i32 = 5;

/// A design in `material` with `effects`, open in Advanced with the Stone tab's cards unfolded.
fn stone_in(page: &Page, material: &str, effects: StoneRenderEffects) {
    prepare(page);
    let mut design = center_points_design(41.0);
    design.material.name = Some(material.to_owned());
    design.render_effects = effects;
    open(page, &file_text(&design));
    show_tab(page, STONE);
    page.ui().global::<StoneModel>().set_clarity_folded(false);
    page.ui().global::<AxisCardModel>().set_axis_folded(false);
    run_jobs(page);
}

fn stone_tab(page: &Page) {
    show_tab(page, STONE);
}

fn sapphire(page: &Page) {
    stone_in(page, "Sapphire", StoneRenderEffects::default());
    shows(page, "Set for This Stone");
}

const SAPPHIRE: &[Surface] = &[surface("Stone: sapphire", stone_tab, nothing)];

/// A Custom color applied to the design and the last tile, Custom, pressed again: its editor
/// is open, and closing it leaves Custom as the design's row.
fn custom_color(page: &Page) {
    stone_in(page, "Sapphire", StoneRenderEffects::default());
    let custom = page
        .ui()
        .global::<StoneModel>()
        .get_color_options()
        .iter()
        .last()
        .expect("the Custom entry");
    press(page, &custom);
    run_jobs(page);
    press(page, "Apply Color");
    run_jobs(page);
    press(page, &custom);
    run_jobs(page);
    shows(page, "Apply Color");
}

const CUSTOM: &[Surface] = &[
    surface("Stone: color editor", stone_tab, nothing),
    unfolded(
        "Stone: naming a color variant",
        |page| {
            stone_tab(page);
            press(page, "Save as Variant...");
            shows(page, "Variant Name");
        },
        // A color editor opened anew has no name row.
        |page| {
            let stone = page.ui().global::<StoneModel>();
            stone.set_color_picker_open(false);
            page.settle();
            stone.set_color_picker_open(true);
            page.settle();
        },
    ),
    // The tiles scroll out of view above the open editor.
    surface(
        "Stone: color tiles",
        |page| {
            stone_tab(page);
            page.scroll_into_view("Custom...");
        },
        nothing,
    ),
    // Custom is the chosen color and its editor is closed: Choose Color... opens it.
    surface(
        "Stone: color editor closed",
        |page| {
            stone_tab(page);
            page.ui()
                .global::<StoneModel>()
                .set_color_picker_open(false);
            page.settle();
            page.scroll_into_view("Choose Color...");
        },
        |page| {
            page.ui().global::<StoneModel>().set_color_picker_open(true);
        },
    ),
];

fn pleochroic(page: &Page) {
    prepare(page);
    open(page, &file_text(&tanzanite()));
    show_tab(page, STONE);
    page.ui().global::<AxisCardModel>().set_axis_folded(false);
    run_jobs(page);
    shows(page, "Best Blue Face-Up");
}

const TANZANITE: &[Surface] = &[surface("Stone: tanzanite", stone_tab, nothing)];

fn silk(page: &Page) {
    stone_in(page, "Sapphire", StoneRenderEffects::default());
    press(page, "Rutile Silk");
    run_jobs(page);
    shows(page, "Set Silk Turn");
}

const SILK: &[Surface] = &[surface("Stone: silk", stone_tab, nothing)];

/// A Chrysoberyl with a Second Axis, which its cat's-eye silk waits for.
fn cats_eye(page: &Page) {
    stone_in(
        page,
        "Chrysoberyl (Yellow)",
        StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_second_azimuth_deg: Some(0.0),
            ..StoneRenderEffects::default()
        },
    );
    shows(page, "Cat's-Eye Silk");
}

fn opal(page: &Page) {
    stone_in(page, "Precious Opal (White)", StoneRenderEffects::default());
    // The card starts folded.
    page.ui().global::<StructureCardModel>().set_folded(false);
    page.settle();
    press(page, "Show Play-of-Color");
    run_jobs(page);
    shows(page, "Reseed");
}

fn labradorite(page: &Page) {
    stone_in(page, "Labradorite", StoneRenderEffects::default());
    // The card starts folded.
    page.ui().global::<StructureCardModel>().set_folded(false);
    page.settle();
    press(page, "Show Schiller");
    run_jobs(page);
    shows(page, "Reseed");
}

const PLAY: &[Surface] = &[surface("Stone: play-of-color", stone_tab, nothing)];

/// A Tourmaline, whose Color Pattern card offers its typical zoning.
fn zoned_species(page: &Page) {
    stone_in(page, "Tourmaline", StoneRenderEffects::default());
    shows(page, "Watermelon");
}

const TYPICAL: &[Surface] = &[surface("Stone: typical zoning", stone_tab, nothing)];

/// The Solid view of a sapphire with its axis lines and handle shown.
fn axis_lines(page: &Page) {
    stone_in(
        page,
        "Sapphire",
        StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 30.0,
            c_axis_azimuth_deg: 40.0,
            ..StoneRenderEffects::default()
        },
    );
    show_tab(page, 0);
    show_view(page, 0);
    page.click_control("Crystal Axis");
    show_view(page, 1);
    run_jobs(page);
    shows(page, "c-axis");
}

const AXIS: &[Surface] = &[surface(
    "Solid view: crystal axis",
    |page| show_view(page, 1),
    nothing,
)];

/// A design that stores its own lighting, so that it can be forgotten.
fn stored_lighting(page: &Page) {
    prepare(page);
    let render = page.ui().global::<RenderModel>();
    render.set_panel_open(true);
    page.settle();
    press(page, "Use This Lighting for This Design");
    run_jobs(page);
    shows(page, "Forget for This Design");
    render.set_panel_open(false);
}

const LIGHTING: &[Surface] = &[surface(
    "Render Settings view: stored lighting",
    |page| page.ui().global::<RenderModel>().set_panel_open(true),
    |page| page.ui().global::<RenderModel>().set_panel_open(false),
)];

const OPTICAL: &[Surface] = &[unfolded(
    "Render view: optical diagnostics",
    |page| {
        show_view(page, 0);
        press(page, "Diagnostics");
        press(page, "Enable Optical Diagnostics");
        run_jobs(page);
    },
    |page| {
        dismiss(page, "Enable Optical Diagnostics");
        dismiss(page, "Diagnostics");
    },
)];

pub(super) const GROUPS: &[Group] = &[
    group(sapphire, false, SAPPHIRE),
    group(custom_color, false, CUSTOM),
    group(pleochroic, false, TANZANITE),
    group(silk, false, SILK),
    group(cats_eye, false, SILK),
    group(opal, false, PLAY),
    group(labradorite, false, PLAY),
    group(zoned_species, false, TYPICAL),
    group(axis_lines, false, AXIS),
    group(stored_lighting, false, LIGHTING),
    group(prepare, false, OPTICAL),
];
