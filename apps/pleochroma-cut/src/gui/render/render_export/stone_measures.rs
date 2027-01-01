//! [`StoneMeasures`]: what the lightings of one export need to know about its stone, measured
//! once on a worker between the capture of the scene and the fan-out.

use crate::{
    MainWindow,
    bridge::export_thread::{SceneSnapshot, StoneLook, TrayOptions},
    gui::{
        background::{Lost, run_in_background},
        render::stone_pose::solid_vertices,
    },
    settings::LightingPreset,
};
use glam::Vec3;
use pleochroma::geometry::{plane::GpuFacetPlane, tool::ToolPrimitive};
use pleochroma_solid::preview::{StoneGeometryBuf, camera::planar_bounding_radius};

/// What the ticked lightings of one export need to know about its stone.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::gui) struct StoneMeasures {
    /// The corners of the finished solid, for a product shot; empty when it closes none.
    pub(in crate::gui) corners: Vec<Vec3>,
    /// The radius a built-in view is framed for; `None` for planes that bound no stone.
    pub(in crate::gui) radius: Option<f64>,
    /// Whether it closes, for a shadow or a reflection on the tray; `None` when nobody asked.
    pub(in crate::gui) look: Option<StoneLook>,
}

/// Which of the three are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) struct Wanted {
    /// The corners of the solid.
    pub(in crate::gui) corners: bool,
    /// The bounding radius.
    pub(in crate::gui) radius: bool,
    /// The look for a closed solid.
    pub(in crate::gui) look: bool,
}

impl Wanted {
    /// Nothing is measured.
    const NOTHING: Self = Self {
        corners: false,
        radius: false,
        look: false,
    };

    /// What the lightings `presets` use.
    #[must_use]
    pub(in crate::gui) fn of(presets: &[LightingPreset]) -> Self {
        let mut wanted = Self::NOTHING;
        for preset in presets {
            let values = preset.values().sanitised();
            wanted.corners |= preset.flags.product_shot;
            wanted.radius |= preset.flags.built_in && values.camera_distance.is_some();
            wanted.look |= TrayOptions::asks(values.stone_shadow, values.tray_reflection);
        }
        wanted
    }
}

impl StoneMeasures {
    /// Measures what `wanted` names of the stone of `planes` and `tools`. Builds solids, so it
    /// is for a worker.
    #[must_use]
    pub(in crate::gui) fn of(
        planes: &[GpuFacetPlane],
        tools: &[ToolPrimitive],
        wanted: Wanted,
    ) -> Self {
        Self {
            corners: if wanted.corners {
                solid_vertices(planes, tools)
            } else {
                Vec::new()
            },
            radius: wanted
                .radius
                .then(|| {
                    planar_bounding_radius(&StoneGeometryBuf {
                        planes: planes.to_vec(),
                        ..StoneGeometryBuf::default()
                    })
                })
                .flatten(),
            look: wanted.look.then(|| StoneLook::at(planes, tools)),
        }
    }
}

/// The answer of the worker, a loss as a sentence.
fn landed(answer: Result<StoneMeasures, Lost>) -> Result<StoneMeasures, String> {
    answer.map_err(|lost| lost.sentence("The stone could not be measured"))
}

/// Measures the stone of `scene` on a worker and gives the result to `then`. With nothing
/// wanted `then` runs at once.
pub(in crate::gui) fn measure_then(
    ui: &MainWindow,
    scene: &SceneSnapshot,
    wanted: Wanted,
    then: impl FnOnce(&MainWindow, Result<StoneMeasures, String>) + 'static,
) {
    if wanted == Wanted::NOTHING {
        then(ui, Ok(StoneMeasures::default()));
        return;
    }
    let planes = scene.active_planes.clone();
    let tools = scene.tools.clone();
    run_in_background(
        "export-measure",
        ui,
        move || StoneMeasures::of(&planes, &tools, wanted),
        move |ui, answer| then(ui, landed(answer)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_presets::{preset, usable};
    use crate::{bridge::render_thread::RenderContext, settings::model::built_in_presets};
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{cell::Cell, rc::Rc, sync::Mutex};

    fn base() -> SceneSnapshot {
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves")
    }

    fn built_in(name: &str) -> LightingPreset {
        built_in_presets()
            .into_iter()
            .find(|preset| preset.name == name)
            .expect("the built-in exists")
    }

    #[test]
    fn only_what_a_ticked_lighting_uses_is_measured() {
        let mut view = preset("Mine", None, usable());
        view.camera_yaw = Some(0.3);
        view.camera_pitch = Some(0.4);
        let mut glossy = view.clone();
        glossy.tray_reflection = 0.04;
        let tray = built_in("Grading tray");
        let shot = built_in("Presentation");
        let tray_values = tray.values().sanitised();
        let tray_asks =
            TrayOptions::asks(tray_values.stone_shadow, tray_values.tray_reflection);
        let framed = shot.values().sanitised().camera_distance.is_some();
        let cases = [
            (Vec::new(), false, false, false),
            (vec![preset("Mood", None, usable())], false, false, false),
            (vec![view], false, false, false),
            (vec![glossy], false, false, true),
            (vec![tray.clone()], false, true, tray_asks),
            (vec![shot.clone()], true, framed, true),
            (vec![tray, shot], true, true, true),
        ];
        for (case, (presets, corners, radius, look)) in cases.into_iter().enumerate() {
            let expected = Wanted {
                corners,
                radius,
                look,
            };
            assert_eq!(Wanted::of(&presets), expected, "case {case}");
        }

        let base = base();
        let (planes, tools) = (&base.active_planes, &base.tools);
        let none = Wanted::NOTHING;
        assert_eq!(
            StoneMeasures::of(planes, tools, none),
            StoneMeasures::default()
        );
        let corners = Wanted {
            corners: true,
            ..none
        };
        assert_eq!(
            StoneMeasures::of(planes, tools, corners),
            StoneMeasures {
                corners: solid_vertices(planes, tools),
                ..StoneMeasures::default()
            }
        );
        let radius = Wanted {
            radius: true,
            ..none
        };
        assert_eq!(
            StoneMeasures::of(planes, tools, radius),
            StoneMeasures {
                radius: planar_bounding_radius(&StoneGeometryBuf {
                    planes: planes.clone(),
                    ..StoneGeometryBuf::default()
                }),
                ..StoneMeasures::default()
            }
        );
        let look = Wanted { look: true, ..none };
        assert_eq!(
            StoneMeasures::of(planes, tools, look),
            StoneMeasures {
                look: Some(StoneLook::at(planes, tools)),
                ..StoneMeasures::default()
            }
        );
        let all = Wanted {
            corners: true,
            radius: true,
            look: true,
        };
        let open = StoneMeasures::of(&[], &[], all);
        assert_eq!(open.corners, [] as [Vec3; 0]);
        assert_eq!(open.radius, None);
        assert_ne!(open.look, Some(StoneLook::at(planes, tools)));
    }

    #[test]
    fn an_export_without_such_a_lighting_measures_nothing_and_goes_on_at_once() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let got = Rc::new(Cell::new(None));
            let kept = Rc::clone(&got);
            let wanted = Wanted::of(&[preset("Mood", None, usable())]);
            measure_then(&ui, &base(), wanted, move |_, measures| {
                kept.set(Some(measures));
            });
            assert_eq!(got.take(), Some(Ok(StoneMeasures::default())));

            for lost in [Lost::NotStarted("no threads".into()), Lost::Panicked] {
                let sentence = landed(Err(lost)).expect_err("a loss is a sentence");
                assert!(
                    sentence.starts_with("The stone could not be measured"),
                    "{sentence}"
                );
            }
            assert!(landed(Ok(StoneMeasures::default())).is_ok());
        });
    }
}
