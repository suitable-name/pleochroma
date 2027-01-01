//! Optical diagnostics at a viewing angle: the panel over the Path-Traced picture, the four
//! layers that draw where light leaves, stays dark or returns and how far the colors spread, and
//! the export that carries the layer and its legend.
//!
//! Manual chapter: "Rendering and Export".
//!
//! The lesson starts from the Rich Teaching Design and looks at the Path-Traced picture first.
//! Switching the diagnostics on reports a UI event (see
//! [`crate::guide::tutorials::viewing_events`]); the three steps after it are reading steps: the
//! panel's layers and the hover readout leave no trace in the design.
//!
//! The Diagnostics button sits on the picture's toolbar whenever the Path-Traced picture shows,
//! in either interface, so no step of this lesson unlocks the Advanced group.

use super::{event, path_traced};
use crate::guide::{
    Group, Guide, GuideCategory, GuideStep, StartingState,
    tutorials::viewing_events::OPTICAL_DIAGNOSTICS_ENABLED,
};

/// The toolbar, the export and Undo: the controls this lesson's steps leave usable.
const ALLOWED: &[Group] = &[Group::History, Group::FileOps, Group::ViewTabs];

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![optical_diagnostics()]
}

fn optical_diagnostics() -> Guide {
    Guide::new(
        "viewing-optical-diagnostics",
        "Optical Diagnostics at a Viewing Angle",
        "Inspect analytical leakage, extinction, light return and dispersion potential over the Path-Traced picture.",
        GuideCategory::Rendering,
    )
    .starting(StartingState::Template(5))
    .step(path_traced(
        "Optical Diagnostics draws over the Path-Traced picture, so start there.",
    ))
    .step(switch_the_diagnostics_on())
    .step(choose_what_it_shows())
    .step(turn_the_stone_and_look_again())
    .step(export_with_the_legend())
}

/// The step that opens the Diagnostics panel and switches the layer on.
fn switch_the_diagnostics_on() -> GuideStep {
    GuideStep::new(
        "Switch the diagnostics on",
        "The Diagnostics panel draws an analysis of the light over the traced picture: where it leaves the stone, where the face stays dark and where it returns.",
    )
    .actions([
        "Click [[Diagnostics]] on the picture's toolbar, then tick [[Enable Optical Diagnostics]] and wait for the map.",
    ])
    .check("A colored layer lies over the picture, and the panel says Analytical light paths at this viewing angle.")
    .why("The layer is for looking only. It follows the stone in the picture and never changes the rendered picture.")
    .goal(event(OPTICAL_DIAGNOSTICS_ENABLED), "Optical Diagnostics enabled")
    .allow(ALLOWED)
}

/// The reading step that names the four layers and what each one draws.
fn choose_what_it_shows() -> GuideStep {
    GuideStep::new(
        "Choose what it shows",
        "The panel's switches choose which kinds of path are drawn, each in its own color and pattern.",
    )
    .actions([
        "[[Windowing (/)]] draws cyan lines where the face is see-through: at least half of the light leaves through the pavilion.",
        "[[Extinction (X)]] draws magenta crosses where the face reads dark and is not a window.",
        "[[Brilliance (Dots)]] draws green dots where light comes back through the stone to the eye.",
        "[[Fire (Dispersion Potential)]] draws gold stipple for how far the colors could spread.",
    ])
    .check("Each switch you tick adds its own marks to the layer over the picture.")
    .why("The shares in the panel count samples of the picture; they are not the percentages of the readout over the picture.")
    .allow(ALLOWED)
}

/// The reading step that turns the stone and reads a region of it.
fn turn_the_stone_and_look_again() -> GuideStep {
    GuideStep::new(
        "Turn the stone and look again",
        "The layer belongs to the view, so it keeps up with the stone.",
    )
    .actions([
        "Drag the picture to turn the stone. The layer goes away while the stone turns and comes back for the new view.",
        "Hover a region of the stone to read where light enters, where it leaves, and how often it reflects.",
    ])
    .check("The layer shows the same pose as the traced picture, and the hover readout names a surface and a reflection count.")
    .why("Light that is not followed further is shown as Unresolved. Looking straight down on this stone, about half of the light under the table leaks through the back. That is right where a window starts, so Windowing may mark nothing there until you turn the stone.")
    .allow(ALLOWED)
}

/// The reading step that exports a picture with the layer and its legend.
fn export_with_the_legend() -> GuideStep {
    GuideStep::new(
        "Export with the legend",
        "An exported picture can carry the layer and a key to its colors.",
    )
    .actions([
        "Choose [[Export]] > [[Picture...]] on the picture's toolbar.",
        "Tick [[Include Optical Diagnostics (4 Samples/Pixel)]] and click [[Start Export]].",
    ])
    .check("The picture gets a legend in its corner, and a text file with the same details sits beside it.")
    .why("With the checkbox clear the export is the plain picture.")
    .allow(ALLOWED)
}

#[cfg(test)]
mod tests {
    use super::guides;

    /// The tutorial is written in American English ("color"), keeps its five steps in order
    /// because the tutorial-video script keys by position, and uses the plain words of the
    /// other lessons: no "HUD", "master switch", "beauty render" or "ray fan".
    #[test]
    fn the_guide_text_says_color_and_keeps_its_five_steps_in_order() {
        let guide = guides()
            .into_iter()
            .next()
            .expect("the optical lesson exists");
        let mut texts = vec![guide.title.clone(), guide.summary.clone()];
        for step in &guide.steps {
            texts.push(step.title.clone());
            texts.push(step.intro.clone());
            texts.extend(step.actions.iter().cloned());
            texts.push(step.check.clone());
            texts.push(step.why.clone());
        }
        for text in &texts {
            assert!(
                !text.to_lowercase().contains(concat!("col", "our")),
                "British spelling in the optical guide: {text}"
            );
            for jargon in ["HUD", "master switch", "beauty render", "ray fan"] {
                assert!(
                    !text.contains(jargon),
                    "the optical guide says {jargon:?}: {text}"
                );
            }
        }
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Look at it in Path-Traced",
                "Switch the diagnostics on",
                "Choose what it shows",
                "Turn the stone and look again",
                "Export with the legend",
            ]
        );
    }
}
