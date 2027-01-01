//! The stone and the camera of one epoch ([`LaneView`]).
//!
//! The guides are the first hit of the stone the tracers draw: the posed stone while the scene
//! carries a pose. Any change of pose, stone or material is another scene and another epoch, so
//! the view is made once, with the scene, and the guide prepass and the redraw of the remote sum
//! both use it. A posed stone therefore never meets guides keyed on the unposed one.

use crate::{
    bridge::{export_thread::SceneSnapshot, frame_cache::guide_pass::GuideCache},
    gui::remote::orchestrator::generation::PictureId,
};
use pleochroma::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, DEFAULT_FOV_DEG},
    },
    render_setup::pose_stone,
};

/// The stone and the camera of one epoch, as the guides and the redraw need them.
pub(in crate::gui::remote::orchestrator) struct LaneView {
    size: (u32, u32),
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    n_d: f32,
    picture: PictureId,
}

impl LaneView {
    /// `None` for a pose that makes no camera, and for an engine that is not denoised.
    pub(in crate::gui::remote::orchestrator) fn of(
        snapshot: &SceneSnapshot,
        size: (u32, u32),
        scene_generation: u64,
    ) -> Option<Self> {
        if !snapshot.engine.denoises() {
            return None;
        }
        let camera = Camera::new(
            snapshot.yaw,
            snapshot.pitch,
            snapshot.distance,
            DEFAULT_FOV_DEG,
        )
        .ok()?
        .with_roll(snapshot.camera_roll)
        .with_pan(snapshot.camera_pan);
        // The path signature refracts at the material's index, so it keys the guides.
        let n_d = snapshot.material.dispersion.n_d();
        // The material takes no part in the geometry, so any material turns the same stone.
        let (planes, tools) = if snapshot.stone_pose.is_identity() {
            (snapshot.active_planes.clone(), snapshot.tools.clone())
        } else {
            let posed = pose_stone(
                snapshot.stone_pose,
                &snapshot.active_planes,
                &snapshot.tools,
                &GemMaterial::diamond(),
            );
            (posed.planes, posed.tools)
        };
        let key = GuideCache::key_for_camera(
            size.0,
            size.1,
            &camera,
            StoneGeometry {
                planes: &planes,
                tools: &tools,
            },
            n_d,
        );
        Some(Self {
            size,
            camera,
            planes,
            tools,
            n_d,
            picture: PictureId {
                key,
                scene_generation,
            },
        })
    }

    /// Width and height in pixels.
    #[must_use]
    pub(in crate::gui::remote::orchestrator) const fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The camera, with the view's roll and pan.
    #[must_use]
    pub(in crate::gui::remote::orchestrator) const fn camera(&self) -> &Camera {
        &self.camera
    }

    /// The planes the guides are traced against: the posed ones, the designed ones for the
    /// identity pose.
    #[must_use]
    pub(in crate::gui::remote::orchestrator) fn planes(&self) -> &[GpuFacetPlane] {
        &self.planes
    }

    /// The tools of the same stone.
    #[must_use]
    pub(in crate::gui::remote::orchestrator) fn tools(&self) -> &[ToolPrimitive] {
        &self.tools
    }

    /// The refractive index of the stone's material.
    #[must_use]
    pub(in crate::gui::remote::orchestrator) const fn n_d(&self) -> f32 {
        self.n_d
    }

    /// The picture a denoised frame of this epoch is valid for.
    #[must_use]
    pub(in crate::gui::remote::orchestrator) const fn picture(&self) -> &PictureId {
        &self.picture
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::RenderContext;
    use pleochroma::{
        render_setup::StonePose,
        renderer::engine::RenderEngine,
    };
    use std::sync::{Arc, Mutex};

    fn stone() -> Vec<GpuFacetPlane> {
        vec![
            GpuFacetPlane {
                normal: [0.0, 1.0, 0.0],
                d: 1.0,
            },
            GpuFacetPlane {
                normal: [0.6, 0.8, 0.0],
                d: 1.2,
            },
            GpuFacetPlane {
                normal: [-0.6, 0.0, 0.8],
                d: 1.1,
            },
        ]
    }

    fn capture(stone_pose: StonePose) -> SceneSnapshot {
        let ctx = Mutex::new(RenderContext {
            active_planes: Arc::new(stone()),
            stone_pose,
            ..RenderContext::default()
        });
        SceneSnapshot::capture(&ctx).expect("default resolves")
    }

    fn key_of(view: &LaneView, planes: &[GpuFacetPlane], tools: &[ToolPrimitive]) -> PictureId {
        PictureId {
            key: GuideCache::key_for_camera(
                64,
                48,
                view.camera(),
                StoneGeometry { planes, tools },
                view.n_d(),
            ),
            scene_generation: 7,
        }
    }

    #[test]
    fn a_posed_stone_is_keyed_on_its_posed_planes() {
        let pose = StonePose {
            tilt_deg: 30.0,
            turn_deg: 20.0,
            spin_deg: 0.0,
        };
        let unposed = capture(StonePose::IDENTITY);
        let view = LaneView::of(&unposed, (64, 48), 7).expect("a view");
        assert_eq!(view.planes(), stone().as_slice());
        assert_eq!(*view.picture(), key_of(&view, &stone(), &unposed.tools));

        let turned_view = LaneView::of(&capture(pose), (64, 48), 7).expect("a view");
        let turned = pose_stone(pose, &stone(), &unposed.tools, &GemMaterial::diamond());
        assert_eq!(turned_view.planes(), turned.planes.as_slice());
        assert_eq!(
            *turned_view.picture(),
            key_of(&turned_view, &turned.planes, &turned.tools)
        );
        assert_ne!(turned_view.picture().key, view.picture().key);
        assert_eq!(view.picture().scene_generation, 7);
        assert_eq!(turned_view.picture().scene_generation, 7);
    }

    #[test]
    fn a_scene_without_guides_has_no_view() {
        let default = capture(StonePose::IDENTITY);
        assert!(LaneView::of(&default, (64, 48), 1).is_some());
        let mut ray_traced = capture(StonePose::IDENTITY);
        ray_traced.engine.engine = RenderEngine::RayTraced;
        assert!(LaneView::of(&ray_traced, (64, 48), 1).is_none());
        let mut no_camera = capture(StonePose::IDENTITY);
        no_camera.distance = 0.0;
        assert!(LaneView::of(&no_camera, (64, 48), 1).is_none());
    }
}
