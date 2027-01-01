//! What the build compiles, and in which order.

use crate::bridge::render_thread::RenderContext;
use pleochroma::{
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    render_setup::{TrayLight, find_material},
    renderer::gpu_backend::{GpuWarmFamilies, warm_plan::WarmStep},
};

/// Every kernel family this build has: the production kernels, the path cache's and, with
/// adaptive sampling built in, the live ones.
pub(super) const ALL_FAMILIES: GpuWarmFamilies = GpuWarmFamilies {
    live: cfg!(feature = "adaptive-sampling"),
    path_cache: true,
};

/// What the job builds, read from the render context when it starts.
pub(super) struct Plan {
    /// The open stone's material, when it resolves.
    pub(super) open: Option<GemMaterial>,
    /// The lighting puts the stone on a tray (Stone Shadow or Tray Reflection), whose kernels
    /// are a variant of their own.
    pub(super) tray: bool,
    /// The live scene is on the tray from its first frame: a Tray Reflection applies at once,
    /// while a Stone Shadow waits for its map and the plain kernels serve until then.
    pub(super) tray_first: bool,
    /// The kernel families of the viewport's own routes: the path cache's and the live ones
    /// only while their viewport switches are on.
    pub(super) viewport: GpuWarmFamilies,
}

impl Plan {
    pub(super) fn from_context(ctx: &RenderContext) -> Self {
        let open = ctx
            .tinted_material_override()
            .or_else(|| find_material(&ctx.custom_materials, &ctx.material_name).cloned());
        // An ultraviolet lamp sends the stone to the processor; its stand-in takes the default
        // lighting instead.
        let preset = if ctx.lighting_preset.is_uv_lamp() {
            LightingPreset::default()
        } else {
            ctx.lighting_preset
        };
        let backdrop = ctx.backdrop.resolve(preset, ctx.light_yaw, ctx.light_pitch);
        let tray_lit = TrayLight {
            hdr: ctx.env_map.is_some(),
            preset,
            backdrop,
        }
        .is_lit();
        let mirror = tray_lit && ctx.tray_reflection > 0.0;
        Self {
            open,
            tray: mirror || (tray_lit && ctx.switches.stone_shadow),
            tray_first: mirror,
            viewport: GpuWarmFamilies {
                live: cfg!(feature = "adaptive-sampling") && ctx.options.adaptive_viewport,
                path_cache: ctx.options.path_cache_viewport,
            },
        }
    }

    /// The families `step` builds. On the viewport's device only its own routes', and no path
    /// cache with the tray, which that route never takes; on the job's own device every family.
    pub(super) const fn families(&self, step: Step) -> GpuWarmFamilies {
        if step.shared {
            GpuWarmFamilies {
                live: self.viewport.live,
                path_cache: self.viewport.path_cache && !step.tray,
            }
        } else {
            ALL_FAMILIES
        }
    }
}

/// One Path-Traced step: a material type, plain or with the tray variant, on the viewport's
/// device (what the live view needs) or on the job's own (the disk cache only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Step {
    /// Index into the job's material list; `0` is the open stone's.
    pub(super) material: usize,
    pub(super) tray: bool,
    /// On the device the viewport shares.
    pub(super) shared: bool,
}

/// The steps in order. First the open stone's type on the viewport's device, in the variant its
/// live scene uses first, then the other variant when a Stone Shadow will switch to it. Then,
/// with a persistent cache only, every type on the job's own device: plain, then with the tray.
pub(super) fn steps(materials: usize, tray: bool, tray_first: bool, persistent: bool) -> Vec<Step> {
    let mut order = Vec::new();
    if materials == 0 {
        return order;
    }
    let live: &[bool] = match (tray, tray_first) {
        (false, _) => &[false],
        (true, false) => &[false, true],
        (true, true) => &[true],
    };
    order.extend(live.iter().map(|&tray| Step {
        material: 0,
        tray,
        shared: true,
    }));
    if persistent {
        let variants: &[bool] = if tray { &[false, true] } else { &[false] };
        for &tray in variants {
            order.extend((0..materials).map(|material| Step {
                material,
                tray,
                shared: false,
            }));
        }
    }
    order
}

pub(super) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The catalogue's step for `step`: the `step.material`-th type, plain or on the tray.
pub(super) fn warm_step_of(catalogue: &[WarmStep], step: Step) -> Option<WarmStep> {
    catalogue
        .iter()
        .filter(|candidate| candidate.tray == step.tray)
        .nth(step.material)
        .cloned()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::bridge::{export_thread::SceneSnapshot, render_thread::PictureSwitches};
    use pleochroma::render_setup::Backdrop;
    use std::sync::Mutex;

    pub(in super::super) const fn shared(tray: bool) -> Step {
        Step {
            material: 0,
            tray,
            shared: true,
        }
    }

    const fn own(material: usize, tray: bool) -> Step {
        Step {
            material,
            tray,
            shared: false,
        }
    }

    #[test]
    fn the_viewport_device_builds_the_open_stone_in_the_variant_its_scene_uses_first() {
        // No tray: the plain kernels, then every type on the job's own device.
        assert_eq!(
            steps(3, false, false, true),
            vec![shared(false), own(0, false), own(1, false), own(2, false)]
        );
        // A Stone Shadow: plain until its map is built, then the tray variant.
        assert_eq!(
            steps(2, true, false, true),
            vec![
                shared(false),
                shared(true),
                own(0, false),
                own(1, false),
                own(0, true),
                own(1, true),
            ]
        );
        // A Tray Reflection: on the tray from the first frame.
        assert_eq!(steps(2, true, true, true)[0], shared(true));
        assert_eq!(steps(2, true, true, true).len(), 5);
    }

    #[test]
    fn a_device_without_a_persistent_cache_builds_the_open_stone_only() {
        assert_eq!(
            steps(3, true, false, false),
            vec![shared(false), shared(true)]
        );
        assert_eq!(steps(3, false, false, false), vec![shared(false)]);
        assert_eq!(steps(0, true, true, true), [] as [Step; 0]);
    }

    /// A plan with a Stone Shadow whose viewport has the path cache on and live passes off.
    pub(in super::super) const fn shadow_plan() -> Plan {
        Plan {
            open: None,
            tray: true,
            tray_first: false,
            viewport: GpuWarmFamilies {
                live: false,
                path_cache: true,
            },
        }
    }

    #[test]
    fn the_viewport_device_builds_only_the_viewport_routes_families() {
        let plan = shadow_plan();
        assert_eq!(
            plan.families(shared(false)),
            GpuWarmFamilies {
                live: false,
                path_cache: true,
            }
        );
        // The cached route never takes a scene on the tray.
        assert!(!plan.families(shared(true)).path_cache);
        assert_eq!(plan.families(own(1, true)), ALL_FAMILIES);
    }

    #[test]
    fn a_job_step_maps_to_the_catalogue_step_of_its_type_and_variant() {
        // A fixed catalogue in `catalogue_steps`' layout (every plain type, then every tray
        // type): a build without GPU support has an empty one, and the mapping is the same
        // either way. `warm_plan`'s own tests pin the layout.
        let types = 3;
        let catalogue: Vec<WarmStep> = [false, true]
            .into_iter()
            .flat_map(|tray| {
                GemMaterial::built_in()[..types]
                    .iter()
                    .map(move |material| WarmStep {
                        material: material.clone(),
                        tray,
                    })
            })
            .collect();
        for material in 0..types {
            for tray in [false, true] {
                let warm = warm_step_of(&catalogue, own(material, tray))
                    .expect("every type has both variants");
                assert_eq!(warm.tray, tray);
                assert_eq!(warm.material.name, GemMaterial::built_in()[material].name);
            }
        }
        assert!(warm_step_of(&catalogue, own(types, false)).is_none());
        // The open stone's type comes first, in whichever variant the job asks for.
        assert_eq!(
            warm_step_of(&catalogue, shared(false)).map(|step| step.material.name),
            Some(catalogue[0].material.name.clone())
        );
    }

    /// The shader variant built at start is the one the scene uses.
    #[test]
    fn the_start_up_plan_and_the_export_agree_on_the_tray() {
        let ring = LightingPreset::RingLights;
        let lit = Backdrop::default();
        for (stone_shadow, tray_reflection, lighting_preset, backdrop, expected) in [
            (true, 0.0, ring, lit, (true, false)),
            (true, 0.04, ring, lit, (true, true)),
            (false, 0.04, ring, lit, (true, true)),
            (false, 0.0, ring, lit, (false, false)),
            (true, 0.04, ring, Backdrop::AsLit, (false, false)),
            (true, 0.04, LightingPreset::Aset, lit, (false, false)),
        ] {
            let ctx = RenderContext {
                switches: PictureSwitches {
                    stone_shadow,
                    ..Default::default()
                },
                tray_reflection,
                lighting_preset,
                backdrop,
                ..Default::default()
            };
            let plan = Plan::from_context(&ctx);
            let snapshot =
                SceneSnapshot::capture(&Mutex::new(ctx)).expect("the default stone resolves");
            assert_eq!((plan.tray, plan.tray_first), expected);
            assert_eq!(snapshot.tray_reflection_applies(), plan.tray_first);
            assert_eq!(
                snapshot.stone_shadow_enabled() || snapshot.tray_reflection_applies(),
                plan.tray
            );
        }
    }
}
