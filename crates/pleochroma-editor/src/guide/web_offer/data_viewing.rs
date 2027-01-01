//! Web overlays for the materials, viewport, rendering and output sections of the learning path.
//!
//! Every `from` text below is a line of the catalogue's lesson, word for word; a test applies each
//! overlay to the catalogue and fails when one no longer matches. On the web the Stone tab holds
//! the material and the stone effects, and a file is a browser download, not a Save dialog.
//! Optical Diagnostics are drawn over the Render tab's picture from its Diagnostics pill, and
//! the export with their legend is the File menu's Export PNG dialog. Color Variants names the
//! browser's COLOR tiles, the Custom editor's chips and the variants kept in this browser.
//! Polish Quality and Haze and Scratch Direction name the Tier tab's Surface Finish list, the
//! Stone tab's Inclusion Haze slider, the Surface Finish view pill in both toolbars and the
//! Preferences dialog's Faceting Machine section, which the guide panel stays above. Materials
//! from Coefficients opens the Gem Material Editor from the same Stone tab and Material Menu,
//! and its toast is a browser message. Ordinary and Extraordinary Curves opens the same dialog:
//! its toast is a browser message, and its last step, which teaches the Inclusion Families and
//! Play-of-Color sections the browser's editor does not draw, is omitted.
//! The Color Pattern lesson keeps its pattern in this browser, reaches its windows from the
//! Stone tab, and reads its toasts as messages.
//! The Design Lighting lesson picks its rig in the Lighting list at the top of the window, and
//! saves or forgets the design's lighting in Render Settings, opened by the Settings pill above
//! the Render tab's picture; its toasts read as messages.
//! The output section's overlays (Save, Open, the .asc and .gcs exports, the cutting sheet and
//! the diagram picture) are in `output`.

mod output;

use super::overlay::{GuideOverlay, StepOverlay, render_tab_goal, toast_is_message};
use crate::guide::{Goal, Group, Perform, tutorials::viewing::CLICK_PATH_TRACED};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    let mut all = vec![
        custom_material(),
        material_coefficients(),
        axis_curves(),
        stone_effects(),
        polish_quality(),
        scratch_direction(),
        ametrine(),
        color_variants(),
        color_pattern(),
        solid_picking(),
        drag_handles(),
        slice(),
        diagram(),
        optical_diagnostics(),
        picture_and_lighting(),
        design_lighting(),
    ];
    all.extend(output::overlays());
    all
}

/// The action line that switches the desktop's picture to Path-Traced, as the browser words it:
/// the browser has no view buttons beside the picture, so the Render tab's Render Settings
/// choose the tracer. Used by the web overlays whose lesson starts with the Path-Traced step.
pub(super) const WEB_PATH_TRACED: &str = "Click the [[Render]] tab above the picture, choose [[Path-Traced]] under QUALITY in [[Render Settings]], and give the picture a moment to settle.";

/// The shared Path-Traced step reworded for the browser: the Render tab's QUALITY pills choose
/// the tracer, and the Solid tab is flat-shaded.
pub(super) fn web_path_traced_step() -> StepOverlay {
    StepOverlay::of("Look at it in Path-Traced")
        .line(
            "Click Path-Traced among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.",
            WEB_PATH_TRACED,
        )
        .line(
            "The picture shows the stone lit with traced light, and the view buttons show Path-Traced as chosen, with Solid chosen as well or on its own.",
            "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY.",
        )
        .line(
            "The Solid view is flat-shaded and shows neither the color of the material nor its effects. From Solid, the click gives Solid and Path-Traced, which shows them too; click Solid to turn the flat layer off. The traced picture also measures the light in the stone, so the verdict can turn to Problem and a red banner can appear for a stone that loses much light. That is the verdict at work, not an error in this lesson.",
            "The Solid tab is flat-shaded and shows none of this.",
        )
}

fn custom_material() -> GuideOverlay {
    GuideOverlay::new("viewing-custom-material")
        .edit(toast_is_message())
        .step(
            StepOverlay::of("What a custom material holds")
                .line(
                    "A body color, and the specific gravity if you know it, which the Rough Planner uses to turn volume into carats.",
                    "A body color, and the specific gravity if you know it, which turns volume into carats.",
                )
                .line(
                    "A custom material is saved in your library and appears in every material list, after the built-ins.",
                    "A custom material is saved in this browser and appears in the material lists beside the built-ins.",
                ),
        )
        .step(
            StepOverlay::of("Use it on the design")
                .line(
                    "In the [[Stone]] tab, open the [[Material]] drop-down: your material is listed after the built-ins.",
                    "In the [[Stone]] tab, open the [[Material]] list: your material is listed with the built-ins.",
                )
                .line(
                    "To change or remove it later, open the [[Gem Material Editor]], pick it and use [[Save]] or [[Delete]].",
                    "To change or remove it later, pick it in the [[Material]] list, open the [[Gem Material Editor]] from the [[Material Menu]] and use [[Save]] or [[Delete]].",
                ),
        )
}

/// Materials from Coefficients: the browser's Stone tab holds the same Refractive Index Curve
/// section, so only the desktop toast becomes a browser message.
fn material_coefficients() -> GuideOverlay {
    GuideOverlay::new("viewing-material-coefficients").edit(toast_is_message())
}

/// Ordinary and Extraordinary Curves: the browser's Gem Material Editor holds the same Per-Axis
/// Curves section and the Stone tab place rule rewrites the way to the Stone tab, so only the
/// desktop toast becomes a browser message and the last step, which teaches the Inclusion
/// Families and Play-of-Color sections the browser's editor does not draw, is omitted. The
/// Material list names its custom materials with the built-ins in one alphabetical list, and
/// the editor opens on the design's material from the Material Menu's New/Edit Material... item.
fn axis_curves() -> GuideOverlay {
    GuideOverlay::new("materials-axis-curves")
        .edit(toast_is_message())
        .step(
            StepOverlay::of("Use it on the design")
                .line(
                    "In the Stone tab, open the [[Material]] drop-down: your material is listed after the built-ins. Pick it.",
                    "In the [[Stone]] tab, open the [[Material]] list: your material is listed with the built-ins. Pick it.",
                )
                .line(
                    "To change the curve later, open the [[Gem Material Editor]], choose your material and click [[Curves]] again.",
                    "To change the curve later, pick it in the [[Material]] list, open the [[Gem Material Editor]] from the [[Material Menu]] and click [[Curves]] again.",
                ),
        )
        .omit("More in the Material Editor")
}

fn stone_effects() -> GuideOverlay {
    GuideOverlay::new("viewing-stone-effects")
        .step(
            StepOverlay::of("Look at the stone in Path-Traced")
                .line(
                    "Click Path-Traced among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.",
                    "Click the [[Render]] tab above the picture, choose [[Path-Traced]] under QUALITY in Render Settings, and give the picture a moment to settle.",
                )
                .line(
                    "The picture shows the stone lit with traced light, and the view buttons show Path-Traced as chosen, with Solid chosen as well or on its own.",
                    "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY.",
                )
                .line(
                    "The Solid view is flat-shaded and does not show haze, a frosted girdle or rounded edges. From Solid, the click gives Solid combined with Path-Traced, which shows them; click Solid to turn the flat layer off.",
                    "The Solid tab is flat-shaded and does not show haze, a frosted girdle or rounded edges.",
                ),
        )
        .step(
            StepOverlay::of("Add inclusion haze")
                .sub("; the change is written to the design when you let go", ""),
        )
        .step(
            StepOverlay::of("One step each, saved with the design").line(
                "The same effects apply to the Render and to the exports of this design. A library design shown view-only shows its effects for looking only: open it for editing to keep them. Every control is unlocked again.",
                "The same effects apply to the Render tab and to the PNG export of this design.",
            ),
        )
}

/// Polish Quality and Haze on the browser: the inspector's Tier tab Surface Finish list, the
/// Stone tab's Inclusion Haze slider and the shared Path-Traced step. The crown's grade is
/// chosen in the Tier tab (the row menu belongs to the desktop), and the Simple | Advanced
/// switch is the header's pill, so the explanation holds as written.
fn polish_quality() -> GuideOverlay {
    GuideOverlay::new("materials-polish-quality")
        .step(web_path_traced_step())
        .step(StepOverlay::of("Polish the crown").drop_line(
            "You can also right-click the row and choose Surface Finish, then Commercial.",
        ))
}

/// Scratch Direction on the browser: the Surface Finish view pill at the top of the Solid tab
/// and at the top right of the Render tab, the inspector's Show Surface Finish checkbox, and
/// the Preferences dialog's Faceting Machine section. The guide panel stays above the dialog,
/// so the panel's explanation holds as written, and the dialog closes with its own Done button.
fn scratch_direction() -> GuideOverlay {
    GuideOverlay::new("materials-scratch-direction")
        .step(web_path_traced_step())
        .step(
            StepOverlay::of("Show Surface Finish")
                .line(
                    "Click Surface Finish in the toolbar above the picture. In a narrow view it is in the toolbar's Show menu: click Show, then Surface Finish. In the inspector, the Show Surface Finish checkbox does the same.",
                    "Click [[Surface Finish]] among the buttons at the top of the Solid tab, or at the top right of the Render tab. In the inspector, the [[Show Surface Finish]] checkbox does the same.",
                )
                .line(
                    "The overlay is for looking only. It is not saved, and it is hidden in the Diagram view.",
                    "The overlay is for looking only. It is not saved, and it is hidden in the Diagram tab.",
                )
                .allow_add(&[Group::Advanced]),
        )
        .step(
            StepOverlay::of("Set the Faceting Machine")
                .line(
                    "Choose Edit, then Preferences... (Ctrl+,). Find the Faceting Machine section.",
                    "Choose [[Edit]], then [[Preferences... (Ctrl+,)]]. Find the Faceting Machine section.",
                )
                .line(
                    "Click Reset to the Plain Machine if you only wanted to look, then click Done.",
                    "Click [[Reset to the Plain Machine]] if you only wanted to look, then close the dialog with [[Done]].",
                )
                .sub("After Done", "After closing the dialog"),
        )
}

fn ametrine() -> GuideOverlay {
    GuideOverlay::new("viewing-ametrine")
        .step(
            StepOverlay::of("Look at both halves in Path-Traced")
                .line(
                    "Click Path-Traced among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.",
                    WEB_PATH_TRACED,
                )
                .line(
                    "From Solid, the click gives Solid combined with Path-Traced, which shows the zones too; click Solid to turn the flat layer off. Ray-Traced shows the zones too; the Solid view alone shows a flat color.",
                    "Ray-Traced shows the zones too; the Solid tab alone shows a flat color.",
                ),
        )
        .step(
            StepOverlay::of("Why the color controls are gray")
                .line(
                    "A design's Body Color in the Stone tab and the Color control of the Render tab are grayed out with a note. The refractive-index override still applies.",
                    "A design's Body Color in the Stone tab is grayed out with a note. The refractive-index override still applies.",
                )
                .line(
                    "To change a zone, open New/Edit Material... in the Stone tab. The Color Pattern section shows both halves as swatches with the note Built-in pattern. Save the material under a new name to change it.",
                    "To change a zone, open [[New/Edit Material...]] in the [[Stone]] tab. The Color Pattern section shows both halves as swatches with the note Built-in pattern. Save the material under a new name to change it.",
                )
                .line(
                    "Saving Ametrine under a new name makes a custom material that keeps both zones, and its pattern can then be edited in the Color Pattern window.",
                    "Saving Ametrine under a new name makes a custom material that keeps both zones, and its pattern can then be edited in the Color Pattern window.",
                )
                .line(
                    "The GPU renders Ametrine as long as the inclusions amount is zero. With inclusions the stone renders on the processor, like every zoned material. Every control is unlocked again.",
                    "Every control is unlocked again.",
                ),
        )
}

/// The browser's Color Variants: the Stone tab's COLOR tiles, the Custom editor under them
/// with one chip for each direction, the Save as Variant... name row and the variants kept
/// in this browser. The last step sends the learner to the Material Reference's COLOR
/// VARIANTS list instead of the desktop's Material Editor.
fn color_variants() -> GuideOverlay {
    GuideOverlay::new("materials-color-variants")
        .step(
            StepOverlay::of("What a color variant is").line(
                "A variant you save yourself is listed after the built-in ones, for every design of that material.",
                "A variant you save yourself is listed after the built-in ones, for every design of that material in this browser.",
            ),
        )
        .step(
            StepOverlay::of("Look at it in Path-Traced")
                .line(
                    "The color of each direction shows where light travels through the stone, so the Path-Traced view is where to look.",
                    "The color of each direction shows where light travels through the stone, so a path-traced picture is where to look.",
                )
                .line(
                    "Click [[Path-Traced]] among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.",
                    WEB_PATH_TRACED,
                )
                .line(
                    "The picture shows the stone lit with traced light, and the view buttons show Path-Traced as chosen, with Solid chosen as well or on its own.",
                    "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY.",
                )
                .line(
                    "The Solid view is flat-shaded and shows neither the color of the material nor its effects. From Solid, the click gives Solid and Path-Traced, which shows them too; click Solid to turn the flat layer off. The traced picture also measures the light in the stone, so the verdict can turn to Problem and a red banner can appear for a stone that loses much light. That is the verdict at work, not an error in this lesson.",
                    "The Solid tab is flat-shaded and shows no color of the material.",
                ),
        )
        .step(
            StepOverlay::of("Set the Along color yourself")
                .line(
                    "Custom opens an editor with one row for each direction of the stone.",
                    "Custom opens an editor with one chip for each direction of the stone.",
                )
                .line(
                    "A sapphire has two rows, [[Along the Axis]] and [[Across the Axis]]. Each shows a swatch and the coarse color of that direction. Under the sliders, Face-Up and one swatch for each direction show the solved colors.",
                    "A sapphire has two direction chips, Along the Axis and Across the Axis, each with a swatch of its color. Under the sliders, the swatches show the solved colors.",
                )
                .line(
                    "Click the [[Along the Axis]] row, move [[Tone]], [[Saturation]] and [[Hue]] to a color you like, and wait for Matching... to end.",
                    "Click the [[Along the Axis]] chip, move [[Tone]], [[Saturation]] and [[Hue]] to a color you like, and wait for Matching... to end.",
                ),
        )
        .step(
            StepOverlay::of("Save it as a variant")
                .line(
                    "Move a slider a little, so the colors are matched again, and wait for Matching... to end. Save as Variant... stays dimmed until they are.",
                    "Move a slider a little and let go, so the colors are matched again, and wait for Matching... to end. [[Save as Variant...]] appears once they are.",
                )
                .line(
                    "Click [[Save as Variant...]] and a name row opens with a suggested name. Type a name of your own, for example Sunset Sapphire, and click [[Save]].",
                    "Click [[Save as Variant...]], type a name in the [[Variant Name]] box, for example Sunset Sapphire, and click [[Save]].",
                )
                .line(
                    "The variant is saved on this computer for the material, and it is one step in the history. The design keeps its own copy of the color.",
                    "The variant is kept in this browser for the material, and it is one step in the history. The design keeps its own copy of the color.",
                ),
        )
        .step(
            StepOverlay::of("Find it in Color Variants")
                .retitle("Find it again")
                .line(
                    "The Gem Material Editor lists every color variant of a material, the built-in ones and your own.",
                    "Your variant stays in the COLOR tiles of every sapphire design in this browser.",
                )
                .line(
                    "Read this step, then click the [[Material Menu]] button (\u{2026}) on the material card in the Stone tab and choose [[New/Edit Material...]]. The [[Gem Material Editor]] opens over the window.",
                    "Look at the COLOR tiles of the Stone tab: your variant sits after the built-in ones.",
                )
                .line(
                    "Scroll to Color Variants. Its Material list starts on the material of this stone. Your variant sits after the built-in ones and says Saved by you.",
                    "Open the [[Material Menu]] (the \u{2026} button on the material card) and click [[Material Reference...]] to read the built-in variants of every material under COLOR VARIANTS.",
                )
                .drop_line("Built-in variants are read-only, and the estimated ones carry an Estimated tag. [[Duplicate]] makes a copy of any variant that you can rename and delete. Rename and [[Delete]] work on your own, and [[Delete]] asks again first.")
                .drop_line("Close the [[Gem Material Editor]] with Cancel when you are done.")
                .line(
                    "Renaming or deleting a variant never changes a design that already uses it. Every control is unlocked again.",
                    "A design keeps its own copy of the color it uses. Every control is unlocked again.",
                ),
        )
}

fn solid_picking() -> GuideOverlay {
    GuideOverlay::new("viewing-solid-picking")
        .step(
            StepOverlay::of("The Solid view")
                .line(
                    "The Solid view shows your design as a flat-shaded stone you can point at.",
                    "The Solid tab shows your design as a flat-shaded stone you can point at.",
                )
                .line(
                    "Choose Solid, Path-Traced, Ray-Traced or Diagram. Solid can stay selected together with either tracer.",
                    "Click the [[Solid]] tab above the picture, if it is not already shown. The [[Render]], [[Solid]] and [[Diagram]] tabs switch the view; [[Render Settings]] chooses [[Path-Traced]] or [[Ray-Traced]].",
                ),
        )
        // The web has no Solid-with-tracer overlay (view mode 2), so this step picks in the
        // Diagram, the other view that shows the stone.
        .step(
            StepOverlay::of("Pick in another view")
                .goal(Goal::ViewMode(3), "The Diagram view")
                .line(
                    "Keep Solid selected and click Path-Traced above the stone.",
                    "Click the [[Diagram]] tab above the stone.",
                )
                .line(
                    "Solid and Path-Traced are both lit, and facet edges are drawn over the traced picture.",
                    "Three flat panels appear: Crown, Pavilion and Profile.",
                )
                .line(
                    "Selecting Solid with a tracer shows which facet boundary belongs to each highlight. Ray-Traced can be combined with Solid too.",
                    "Picking works in the Diagram too: a click on a facet selects its whole tier there as well.",
                ),
        )
        .step(
            StepOverlay::of("A Ray-Traced picture")
                .line(
                    "Click Ray-Traced above the stone.",
                    "Click the [[Render]] tab, then choose [[Ray-Traced]] under QUALITY in Render Settings.",
                )
                .sub(", alone or with Solid still chosen,", ","),
        )
}

fn drag_handles() -> GuideOverlay {
    GuideOverlay::new("viewing-drag-handles")
        .step(StepOverlay::of("Select a tier").line(
            "Click a facet of the ring around the table (Crown Main).",
            "Click the [[Solid]] tab above the picture, if it is not open, then click a facet of the ring around the table (Crown Main).",
        ))
        .edit(toast_is_message())
}

fn slice() -> GuideOverlay {
    GuideOverlay::new("viewing-slice")
        .step(StepOverlay::of("Switch Slice on").line(
            "Make sure the Solid button is lit among the view buttons at the top left of the picture (Solid alone, or Solid together with a tracer).",
            "Click the [[Solid]] tab above the picture, if it is not already chosen.",
        ))
}

fn diagram() -> GuideOverlay {
    GuideOverlay::new("viewing-diagram")
        .summary(
            "Read the crown, pavilion and profile panels and pick a facet on the flat diagram.",
        )
        .step(
            StepOverlay::of("Switch to the Diagram")
                .line(
                    "Click Diagram above the stone.",
                    "Click the [[Diagram]] tab above the stone.",
                )
                .sub(": switching to it puts the Cut To slider back to Finished", ""),
        )
        .step(
            StepOverlay::of("Pick a facet")
                .sub(", and its handles A, D and I appear on a panel", ""),
        )
        // The web hides the handles in the Diagram, so there is nothing to drag there.
        .omit("Drag a handle on the diagram")
        .step(
            StepOverlay::of("Back to all three")
                .drop_line("Press Ctrl+Z to put back the angle you changed."),
        )
}

/// Optical Diagnostics on the browser: the shared Path-Traced step, the Diagnostics pill at the
/// top right of the Render tab's picture with its panel, and the File menu's Export PNG dialog
/// with the legend option.
fn optical_diagnostics() -> GuideOverlay {
    GuideOverlay::new("viewing-optical-diagnostics")
        .step(
            StepOverlay::of("Look at it in Path-Traced")
                .line(
                    "Click Path-Traced among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.",
                    WEB_PATH_TRACED,
                )
                .line(
                    "The picture shows the stone lit with traced light, and the view buttons show Path-Traced as chosen, with Solid chosen as well or on its own.",
                    "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY.",
                )
                .line(
                    "The Solid view is flat-shaded and shows neither the color of the material nor its effects. From Solid, the click gives Solid and Path-Traced, which shows them too; click Solid to turn the flat layer off. The traced picture also measures the light in the stone, so the verdict can turn to Problem and a red banner can appear for a stone that loses much light. That is the verdict at work, not an error in this lesson.",
                    "The Solid tab is flat-shaded and shows none of this.",
                ),
        )
        .step(StepOverlay::of("Switch the diagnostics on").line(
            "Click Diagnostics on the picture's toolbar, then tick Enable Optical Diagnostics and wait for the map.",
            "Click [[Diagnostics]] at the top right of the Render tab's picture, then tick [[Enable Optical Diagnostics]] and wait for the map.",
        ))
        .step(
            StepOverlay::of("Export with the legend")
                .line(
                    "Choose Export > Picture... on the picture's toolbar.",
                    "Choose [[Export PNG...]] in the File menu, tick [[Include Optical Diagnostics (4 Samples/Pixel)]], then click [[Export]]: the picture downloads with its legend and a text file beside it.",
                )
                .drop_line("Tick Include Optical Diagnostics (4 Samples/Pixel) and click Start Export."),
        )
}

fn picture_and_lighting() -> GuideOverlay {
    GuideOverlay::new("viewing-live-render")
        .title("Render and Lighting")
        .step(open_render_step())
        .step(
            StepOverlay::of("Turn the stone and move the light")
                .drop_line("Click the mouse button at the bottom left to see all the gestures (Gestures); it opens by itself the first time and closes when you first drag in the view.")
                .line(
                    "In the traced views, right-drag, or drag with the Shift key held and the left button, moves the light; a middle-drag pans.",
                    "Move the light with [[Light Azimuth]] and [[Light Elevation]] under [[Settings]].",
                )
                .line(
                    "Front, Top and Turn 90\u{b0} snap the camera to the standard poses; Reset Camera next to them puts the camera and the light back. Below about 1040 px of picture width these tools fold into a View menu.",
                    "[[Front]], [[Top]] and [[Reset]] in the [[Solid]] tab's toolbar snap the camera to the standard poses and back; the Render tab shows the same pose.",
                )
                .line(
                    "The picture answers to the mouse in every view mode.",
                    "The picture answers to the mouse as the Solid tab does.",
                )
                .line(
                    "Turning the stone turns it in every view mode, so Solid, Path-Traced and Ray-Traced always show the same pose.",
                    "Turning the stone here turns it in the Solid tab too, so the two always show the same pose.",
                ),
        )
        .step(
            StepOverlay::of("Choose a lighting rig")
                .highlight("lighting_combo")
                .line(
                    "The Lighting tab of the side panel changes the light the stone sits in.",
                    "The Lighting list changes the light the stone sits in.",
                )
                .line(
                    "Open the Lighting tab in the tab row of the side panel (or press Ctrl+Alt+2). The rig card at the top shows the rig the picture is lit by.",
                    "Open the [[Lighting]] list at the top of the window.",
                )
                .line(
                    "Click Change on the rig card and choose a different rig in the gallery, for example Gem Studio Ring Lights, or the daylight rig.",
                    "Choose a different rig, for example Gem Studio Ring Lights, or the daylight rig.",
                )
                .line(
                    "A toast names the rig, and the picture starts again under the new light.",
                    "The Lighting list reads the rig you chose, and the picture starts again under the new light.",
                )
                .sub("The gallery lists LIT MODELS, STUDIO and ANALYSIS rigs. ", ""),
        )
        .step(
            StepOverlay::of("The Lighting tab")
                .retitle("Render Settings")
                .line(
                    "Everything else about the light is in the Lighting tab, beside the picture.",
                    "Everything else about the light is in Render Settings, opened with [[Settings]] above the picture.",
                )
                .line(
                    "The Lighting button in the tab row of the side panel (or Ctrl+Alt+2) opens the tab; the step has opened it for you.",
                    "Click [[Settings]] above the picture to open the panel.",
                )
                .line(
                    "From the top it holds the rig card (with Change, which opens the gallery of rigs), MAIN LIGHT (the dome, the azimuth and elevation fields, Exposure), SURROUNDINGS (the backdrop As Lit, Black, Gray, White, Stone Shadow, Tray Reflection, STONE POSE, the HDR map), the Viewer card (Surface Glare and Head Shadow) and the list of saved lightings.",
                    "It holds the lighting rig, the light direction, the exposure, the HDR map and backdrop, the surface glare and the head shadow, and the render quality.",
                )
                .line(
                    "The Viewer card and the Tilt, Turn and Spin rows of STONE POSE are Advanced controls; the step shows them for you.",
                    "The surface glare and head shadow rows are Advanced controls; the step shows them for you.",
                )
                .drop_line("The Stone button (Ctrl+Alt+1) opens the Stone tab, the Render button (Ctrl+Alt+3) the Render tab, and Tiers brings back the tier editor.")
                .line(
                    "Advanced shows Surface Glare and Head Shadow on the Viewer card and Tilt, Turn and Spin under STONE POSE. A saved lighting stores the rig, main light direction, exposure, glare, backdrop, Stone Shadow, head shadow and HDR map. The camera pose is stored only when you switch on Include the camera pose.",
                    "Advanced shows Surface Glare and Head Shadow in Render Settings. These controls change how the stone looks under the chosen light.",
                ),
        )
        .step(
            StepOverlay::of("The stone's material")
                .drop_line("Preview As... (an Advanced control; the step shows it for you) shows the same stone in another material without changing the design. While it is on, an amber Previewing badge says so under the view buttons and in the export dialogs, and Back to Design ends it.")
                .drop_line("A preview never starts by itself, so the picture, an export and the tilt video always use the design's material unless you can see the Previewing badge. The Advanced interface shows Preview As...; Simple hides it."),
        )
        .step(
            StepOverlay::of("Back to the Tiers tab")
                .retitle("Back to the Solid tab")
                .highlight("")
                .line(
                    "The Tiers tab is where you change the design.",
                    "The Solid tab is where you change the design with the handles.",
                )
                .line(
                    "Click Tiers in the tab row of the side panel.",
                    "Click [[Solid]], the tab next to Render.",
                ),
        )
}

/// The "open the Render tab" step of the traced-picture lesson.
pub(super) fn open_render_step() -> StepOverlay {
    StepOverlay::of("Look at the traced picture")
        .retitle("Open the Render tab")
        .highlight("live_render_tab")
        .goal_with_perform(render_tab_goal(), "The Render view", Perform::ViewMode(1))
        .line("The Path-Traced view", "The Render view")
        .line(
            "The picture shows the physically based stone when you ask for a traced view: the light, the material and the dispersion as they really behave.",
            "The Render tab is the physically based picture of the stone: the light, the material and the dispersion as they really behave.",
        )
        .line(
            "Click Path-Traced among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.",
            "Click [[Render]], the first tab above the picture (or press Alt+1).",
        )
        .line(
            "The picture shows the stone lit with traced light and settles after a moment; the status pill at the bottom right shows the progress. The view buttons show Path-Traced as chosen, with Solid chosen as well or on its own.",
            "The Render view opens and the stone is traced with light. The Settings button holds the lighting and quality controls.",
        )
        .line(
            "The Solid view is quick and flat-shaded. Path-Traced is slower and shows color play, so it settles after a moment. From Solid, the click gives Solid combined with Path-Traced; click Solid to turn the flat layer off.",
            "The Solid tab is quick and flat-shaded. The Render tab is traced, which is slower and shows color play, so it settles after a moment.",
        )
}

/// The Design Lighting lesson on the browser: the Lighting list at the top of the window picks
/// the rig, the Settings pill above the Render tab's picture opens Render Settings, where the
/// lighting is saved for the design or forgotten again, and each toast reads as a message. The
/// browser has no view-only library preview.
fn design_lighting() -> GuideOverlay {
    GuideOverlay::new("viewing-design-lighting")
        .step(
            StepOverlay::of("Choose the lighting")
                .highlight("lighting_combo")
                .line(
                    "Open the [[Lighting]] tab in the tab row of the side panel (or press Ctrl+Alt+2).",
                    "Open the [[Lighting]] list at the top of the window and choose a rig you like.",
                )
                .drop_line(
                    "Click [[Change]] on the rig card and choose a rig that you want this design to keep.",
                )
                .line(
                    "A toast names the rig.",
                    "The Lighting list reads the rig you chose.",
                )
                .line(
                    "The main light, exposure, surface glare, head shadow, the backdrop, Stone Shadow and an HDR map belong to the lighting too; the Lighting tab changes them.",
                    "The main light, exposure, surface glare, head shadow, the backdrop, Stone Shadow and an HDR map belong to the lighting too; Render Settings changes them.",
                ),
        )
        .step(
            StepOverlay::of("Save it for this design")
                .highlight("lighting_tab")
                .line(
                    "Saving is one button in the Lighting tab, beside the picture.",
                    "Saving is one button in Render Settings, opened with [[Settings]] above the picture.",
                )
                .line(
                    "Keep the Lighting tab open (Ctrl+Alt+2 brings it back).",
                    "Click [[Settings]] above the Render tab's picture to open [[Render Settings]].",
                )
                .line(
                    "Scroll to SAVED LIGHTINGS and look for the group called Lighting This Design Opens With under the chips.",
                    "Under LIGHTING, find the group called Lighting This Design Opens With.",
                )
                .line(
                    "A toast says Saved. This design will open with this lighting.",
                    "A message says Saved. This design will open with this lighting.",
                )
                .sub(
                    "kept in your library on this computer",
                    "kept in the library of this browser",
                ),
        )
        .step(
            StepOverlay::of("Forget it again")
                .highlight("lighting_tab")
                .line("Keep the Lighting tab open.", "Keep Render Settings open.")
                .line(
                    "Under Lighting This Design Opens With, click [[Forget for This Design]] (it appears once lighting is saved). The design's own saved lighting wears a star among the saved chips.",
                    "Under Lighting This Design Opens With, click [[Forget for This Design]] (it appears once lighting is saved).",
                )
                .line(
                    "A toast says This design now uses your normal lighting.",
                    "A message says This design now uses your normal lighting.",
                ),
        )
        .step(
            StepOverlay::of("Where a design's lighting applies").drop_line(
                "A library design shown view-only is previewed under your normal lighting, not its saved one.",
            ),
        )
}

/// The Color Pattern lesson on the browser: its pattern is kept in this browser, its windows
/// open from the Stone tab's Material Menu, the tracer is the Render tab's QUALITY pill, and its
/// toasts read as messages.
fn color_pattern() -> GuideOverlay {
    GuideOverlay::new("viewing-color-pattern")
        .edit(toast_is_message())
        .step(
            StepOverlay::of("What a Color Pattern is").line(
                "A pattern is kept with its material in your library on this computer, so every design that uses the material shows it.",
                "A pattern is kept with its material in this browser, so every design that uses the material shows it.",
            ),
        )
        .step(
            StepOverlay::of("Make a material with a color").sub(
                "A pattern starts from the material's own color, and only a color made with Pick... gives it one. A swatch alone does not: the Color Pattern section then says Pick a color for this material first.",
                "A pattern starts from the material's own color, and only a color made with Pick... gives it one. A swatch alone does not: the Color Pattern section then says Pick a color for this material first. If the name is taken, click Overwrite.",
            ),
        )
        .step(
            StepOverlay::of("Look at it in Path-Traced")
                .line(
                    CLICK_PATH_TRACED,
                    WEB_PATH_TRACED,
                )
                .line(
                    "From Solid, the click gives Solid combined with Path-Traced, which shows the zones too; click Solid to turn the flat layer off. Ray-Traced shows the zones too.",
                    "Ray-Traced shows the zones too; the Solid tab alone shows a flat color.",
                ),
        )
        .step(
            StepOverlay::of("Change or remove the pattern").line(
                "A stone of a species known for its zoning, such as a sapphire or a tourmaline, also offers Typical Zoning in one step: open the [[Color]] pill above the picture (or look in the Stone tab, below the Color Pattern card) and pick a pattern. It uses the stone's own color, or the material's color variants where it has them.",
                "A stone of a species known for its zoning, such as a sapphire or a tourmaline, also offers Typical Zoning in one step: in the [[Stone]] tab, below the tier table, pick a pattern under Typical Zoning in the Color Pattern card. It uses the stone's own color, or the material's color variants where it has them.",
            ),
        )
}
