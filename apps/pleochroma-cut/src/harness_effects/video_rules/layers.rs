//! How the video of the optical lesson switches a diagnostic layer: one press, and a wait of its
//! own for the picture that shows it.

/// A layer of the Optical Diagnostics panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpticalLayer {
    /// The see-through part of the face.
    Windowing,
    /// The dark part that is no window.
    Extinction,
    /// The light that comes back, drawn as dots.
    Brilliance,
    /// The dispersion potential.
    Fire,
}

impl OpticalLayer {
    /// The check box's name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Windowing => "Windowing (/)",
            Self::Extinction => "Extinction (X)",
            Self::Brilliance => "Brilliance (Dots)",
            Self::Fire => "Fire (Dispersion Potential)",
        }
    }
}

/// The panel as a route works it.
pub trait LayerPanel {
    /// The picture on screen, told apart from a later one.
    type Picture;

    /// Waits until the map on screen is the final one.
    fn wait_until_final(&mut self) -> bool;

    /// Whether `layer` is switched on.
    fn is_on(&self, layer: OpticalLayer) -> bool;

    /// The picture on screen now.
    fn picture(&self) -> Self::Picture;

    /// Presses the check box of `layer`.
    ///
    /// # Errors
    ///
    /// The box cannot be pressed.
    fn press(&mut self, layer: OpticalLayer) -> Result<(), String>;

    /// Waits for a ready picture that is not `before`.
    fn wait_for_new(&mut self, before: &Self::Picture) -> bool;
}

/// Switches `layer` to `on` and waits for the picture that shows it; a layer that is already
/// right is left alone.
///
/// # Errors
///
/// The map was not finished, the box did not take the press, or no new picture came.
pub fn switch_layer<P: LayerPanel>(
    panel: &mut P,
    layer: OpticalLayer,
    on: bool,
) -> Result<(), String> {
    if panel.is_on(layer) == on {
        return Ok(());
    }
    let label = layer.label();
    let word = if on { "on" } else { "off" };
    if !panel.wait_until_final() {
        return Err(format!(
            "the diagnostic map was not finished before {label} was switched {word}"
        ));
    }
    let before = panel.picture();
    panel.press(layer)?;
    if panel.is_on(layer) != on {
        return Err(format!("{label} did not switch {word}"));
    }
    if panel.wait_for_new(&before) {
        Ok(())
    } else {
        Err(format!(
            "the picture did not change after {label} was switched {word}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{LayerPanel, OpticalLayer, switch_layer};

    /// A panel in which the picture is a number and a dead or stuck layer can be chosen.
    struct Fake {
        on: [bool; 4],
        picture: u32,
        dead: Option<OpticalLayer>,
        stuck: Option<OpticalLayer>,
        is_final: bool,
        refines: bool,
        refuses: bool,
        /// The pictures the wait sees one after the other; `None` is "not ready". Empty: the
        /// picture of the panel.
        beats: Vec<Option<u32>>,
        presses: Vec<&'static str>,
    }

    const fn slot(layer: OpticalLayer) -> usize {
        match layer {
            OpticalLayer::Windowing => 0,
            OpticalLayer::Extinction => 1,
            OpticalLayer::Brilliance => 2,
            OpticalLayer::Fire => 3,
        }
    }

    /// Windowing on, the rest off, and a map that is final.
    fn fake() -> Fake {
        Fake {
            on: [true, false, false, false],
            picture: 10,
            dead: None,
            stuck: None,
            is_final: true,
            refines: false,
            refuses: false,
            beats: Vec::new(),
            presses: Vec::new(),
        }
    }

    impl LayerPanel for Fake {
        type Picture = u32;

        fn wait_until_final(&mut self) -> bool {
            if self.refines {
                self.picture += 1;
                self.refines = false;
            }
            self.is_final
        }

        fn is_on(&self, layer: OpticalLayer) -> bool {
            self.on[slot(layer)]
        }

        fn picture(&self) -> u32 {
            self.picture
        }

        fn press(&mut self, layer: OpticalLayer) -> Result<(), String> {
            if self.refuses {
                return Err("no box".into());
            }
            self.presses.push(layer.label());
            if self.stuck != Some(layer) {
                self.on[slot(layer)] = !self.on[slot(layer)];
            }
            if self.dead != Some(layer) {
                self.picture += 1;
            }
            Ok(())
        }

        fn wait_for_new(&mut self, before: &u32) -> bool {
            if self.beats.is_empty() {
                self.picture != *before
            } else {
                self.beats.iter().flatten().any(|picture| picture != before)
            }
        }
    }

    const DEAD_EXTINCTION: &str = "the picture did not change after Extinction (X) was switched on";

    #[test]
    fn a_layer_that_never_appears_fails_its_own_switch() {
        let mut panel = Fake {
            dead: Some(OpticalLayer::Extinction),
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Windowing, false),
            Ok(())
        );
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Extinction, true),
            Err(DEAD_EXTINCTION.to_owned())
        );

        // One wait behind both presses does not see the dead layer.
        let mut panel = Fake {
            dead: Some(OpticalLayer::Extinction),
            ..fake()
        };
        let before = panel.picture();
        assert_eq!(panel.press(OpticalLayer::Windowing), Ok(()));
        assert_eq!(panel.press(OpticalLayer::Extinction), Ok(()));
        assert!(panel.wait_for_new(&before));
    }

    #[test]
    fn a_map_that_is_still_refined_is_no_answer_to_a_switch() {
        let mut panel = Fake {
            refines: true,
            dead: Some(OpticalLayer::Extinction),
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Extinction, true),
            Err(DEAD_EXTINCTION.to_owned())
        );
    }

    #[test]
    fn a_layer_that_is_already_right_is_not_pressed() {
        let mut panel = Fake {
            is_final: false,
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Windowing, true),
            Ok(())
        );
        assert_eq!(panel.presses, [] as [&str; 0]);
        let labels = [
            OpticalLayer::Windowing,
            OpticalLayer::Extinction,
            OpticalLayer::Brilliance,
            OpticalLayer::Fire,
        ]
        .map(OpticalLayer::label);
        assert_eq!(
            labels,
            [
                "Windowing (/)",
                "Extinction (X)",
                "Brilliance (Dots)",
                "Fire (Dispersion Potential)",
            ]
        );
    }

    #[test]
    fn a_press_that_does_nothing_is_an_error() {
        let mut panel = Fake {
            stuck: Some(OpticalLayer::Windowing),
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Windowing, false),
            Err("Windowing (/) did not switch off".to_owned())
        );
        let mut panel = Fake {
            refuses: true,
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Windowing, false),
            Err("no box".to_owned())
        );
    }

    #[test]
    fn an_unfinished_map_stops_before_the_press() {
        let mut panel = Fake {
            is_final: false,
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Brilliance, true),
            Err(
                "the diagnostic map was not finished before Brilliance (Dots) was switched on"
                    .to_owned()
            )
        );
        assert_eq!(panel.presses, [] as [&str; 0]);
    }

    #[test]
    fn the_fire_layer_waits_for_its_own_map() {
        let old = fake().picture;
        let mut panel = Fake {
            beats: vec![Some(old), None, None, Some(old + 1)],
            ..fake()
        };
        assert_eq!(switch_layer(&mut panel, OpticalLayer::Fire, true), Ok(()));
        assert_eq!(panel.presses, ["Fire (Dispersion Potential)"]);

        let mut panel = Fake {
            beats: vec![Some(old), None, None],
            ..fake()
        };
        assert_eq!(
            switch_layer(&mut panel, OpticalLayer::Fire, true),
            Err(
                "the picture did not change after Fire (Dispersion Potential) was switched on"
                    .to_owned()
            )
        );
        assert_eq!(panel.presses.len(), 1);
    }
}
