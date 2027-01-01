use super::{super::ViewColor, *};
use pleochroma_net::scene::effects::{EdgeSpec, MachineSpec};
use std::sync::atomic::{AtomicU64, Ordering};

const EDGE: EdgeSpec = EdgeSpec {
    width: 0.008,
    alpha: 0.12,
    halo_rq_nm: 0.0,
};

/// A job stone whose record names a machine of its own, with or without an abraded edge.
fn a_job_stone_with_machine(edge: EdgeSpec) -> JobStone {
    let mut stone = a_job_stone(Vec::new());
    stone.effects.edge = edge;
    stone.effects.machine.arm_offset_deg = 22.0;
    stone
}

fn choose_arm_offset(ctx: &mut RenderContext, degrees: f32) {
    let mut machine = ctx.faceting_machine;
    machine.arm_offset_deg = degrees;
    ctx.set_faceting_machine(machine);
}

fn claim_stone(ctx: &mut RenderContext, owner: PlanesOwner) {
    assert!(ctx.claim_active_planes(Arc::new(Vec::new()), None, owner));
}

// ---- the faceting machine across a job view ----------------------------------------

#[test]
fn a_machine_chosen_during_a_job_view_is_the_machine_of_the_stone_that_comes_back() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(StandardGemCuts::emerald_cut()),
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    ctx.set_design_physics(None, None, None, EDGE);
    let held = ctx.hold_stone();
    assert!(ctx.claim_job_geometry(5, a_job_stone_with_machine(EDGE)));
    choose_arm_offset(&mut ctx, 7.0);
    assert_eq!(ctx.scene_effects.machine.arm_offset_deg, 22.0);
    ctx.put_stone_back(held);
    assert_eq!(ctx.scene_effects.machine.arm_offset_deg, 7.0);
    assert_eq!(
        ctx.scene_effects.machine,
        MachineSpec::from_machine(&ctx.faceting_machine)
    );
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 1 });
}

#[test]
fn a_claim_after_a_job_takes_the_users_machine_also_without_facet_words() {
    let without_edge = MachineSpec::default().arm_offset_deg;
    for (edge, expected) in [(EDGE, 7.0), (EdgeSpec::default(), without_edge)] {
        let mut ctx = RenderContext::default();
        choose_arm_offset(&mut ctx, 7.0);
        assert!(ctx.claim_job_geometry(5, a_job_stone_with_machine(edge)));
        assert_eq!(ctx.scene_effects.machine.arm_offset_deg, 22.0);
        assert!(ctx.claim_active_planes(
            Arc::new(StandardGemCuts::emerald_cut()),
            None,
            PlanesOwner::Editor { generation: 1 },
        ));
        assert_eq!(ctx.scene_effects.facet_surfaces, [] as [u32; 0]);
        assert_eq!(
            ctx.scene_effects.machine.arm_offset_deg.to_bits(),
            expected.to_bits()
        );
    }
}

#[test]
fn a_held_stone_comes_back_whole() {
    let generation = Arc::new(AtomicU64::new(7));
    let mut ctx = RenderContext {
        editor_generation: Some(Arc::clone(&generation)),
        ..RenderContext::default()
    };
    claim_stone(&mut ctx, PlanesOwner::Editor { generation: 7 });
    "Sapphire".clone_into(&mut ctx.material_name);

    let planes = Arc::new(StandardGemCuts::emerald_cut());
    let tools = a_ball();
    let owner = PlanesOwner::Catalogue { entry_id: 4 };
    assert!(ctx.claim_active_geometry(
        Arc::clone(&planes),
        Arc::clone(&tools),
        vec![(1, 0)],
        6,
        Some((96, 0.5)),
        owner,
    ));
    ctx.claim_active_frosted(vec![0, 2]);
    ctx.claim_active_surfaces(vec![(planes[0], 5)]);
    ctx.set_design_physics(None, None, None, EDGE);
    let effects = ctx.scene_effects.clone();

    let held = ctx.hold_stone();
    generation.store(8, Ordering::Relaxed);
    assert!(ctx.claim_job_geometry(9, a_job_stone(Vec::new())));
    ctx.editor_material_stash = None;
    assert_eq!(ctx.catalogue_over_generation, Some(8));
    assert!(ctx.job_design.is_some());

    ctx.put_stone_back(held);
    assert!(Arc::ptr_eq(&ctx.active_planes, &planes));
    assert!(Arc::ptr_eq(&ctx.active_tools, &tools));
    assert_eq!(ctx.active_frosted.as_slice(), [0, 2]);
    assert_eq!(ctx.active_placements, vec![(1, 0)]);
    assert_eq!(ctx.active_preform_planes, 6);
    assert_eq!(ctx.design_gear, Some((96, 0.5)));
    assert_eq!(ctx.surface_table.len(), 1);
    assert_eq!(ctx.surface_table[0].1, 5);
    assert_eq!(ctx.scene_effects, effects);
    assert_eq!(ctx.planes_owner, owner);
    assert_eq!(ctx.catalogue_over_generation, Some(7));
    assert_eq!(
        ctx.editor_material_stash
            .as_ref()
            .map(|stash| stash.name.as_str()),
        Some("Sapphire")
    );
    assert!(ctx.job_design.is_none());
}

// ---- the traced index and the default light ------------------------------------------

fn my_garnet() -> GemMaterial {
    GemMaterial::new_custom("My Garnet", 1.79, 0.02, 0.0, [0.0; 3])
}

#[test]
fn the_traced_index_is_the_override_else_the_named_material_else_zero() {
    let garnet = my_garnet().dispersion.n_d();
    let sapphire = GemMaterial::sapphire().dispersion.n_d();
    assert_ne!(garnet.to_bits(), sapphire.to_bits(), "premise");
    let quartz = GemMaterial::by_name("Quartz")
        .expect("built-in")
        .dispersion
        .n_d();
    let color = ViewColor::triple_only([0.2, 0.4, 2.8]);
    for (name, override_material, view_color, expected) in [
        ("my garnet", None, None, garnet),
        ("my garnet", Some(GemMaterial::sapphire()), None, sapphire),
        ("No Such Stone", None, None, 0.0),
        ("Quartz", None, Some(color), quartz),
    ] {
        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![my_garnet()]),
            material_name: name.to_owned(),
            material_override: override_material,
            ..RenderContext::default()
        };
        ctx.follows.material_linked = view_color.is_none();
        ctx.view_body_color = view_color;
        assert_eq!(ctx.active_n_d().to_bits(), expected.to_bits(), "{name}");
    }
}

#[test]
fn a_named_material_is_read_from_the_shared_table() {
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![my_garnet()]),
        material_name: "Quartz".to_owned(),
        ..RenderContext::default()
    };
    let entry = GemMaterial::built_in()
        .iter()
        .find(|m| m.name == "Quartz")
        .expect("built-in");
    assert!(std::ptr::eq(ctx.base_material().expect("resolves"), entry));
    "My Garnet".clone_into(&mut ctx.material_name);
    assert!(std::ptr::eq(
        ctx.base_material().expect("resolves"),
        &raw const ctx.custom_materials[0]
    ));
}

#[test]
fn a_new_context_is_lit_from_the_default_direction_of_the_settings() {
    let ctx = RenderContext::default();
    let settings = crate::settings::model::AppSettings::default();
    assert_eq!(
        ctx.light_yaw.to_bits(),
        settings.light_yaw_deg.to_radians().to_bits()
    );
    assert_eq!(
        ctx.light_pitch.to_bits(),
        settings.light_pitch_deg.to_radians().to_bits()
    );
}

// ---- the frozen light of a job -------------------------------------------------------

#[test]
fn the_frozen_light_answers_while_its_controls_match() {
    use crate::settings::model::Backdrop;
    use pleochroma::{
        optics::raytracer::metered_exposure, renderer::env_map::EnvironmentMap,
    };

    let frozen = || {
        let mut ctx = RenderContext::default();
        ctx.freeze_job_light(1.3, 0.5, false);
        ctx
    };
    let bits = |ctx: &RenderContext| {
        (
            ctx.effective_exposure().to_bits(),
            ctx.effective_backdrop().to_bits(),
        )
    };
    let metered = |ctx: &RenderContext| {
        metered_exposure(
            ctx.exposure,
            ctx.lighting_preset,
            ctx.light_yaw,
            ctx.light_pitch,
        )
        .to_bits()
    };
    let tray = |ctx: &RenderContext| {
        ctx.backdrop
            .resolve(ctx.lighting_preset, ctx.light_yaw, ctx.light_pitch)
            .to_bits()
    };
    assert_eq!(bits(&frozen()), (1.3_f32.to_bits(), 0.5_f32.to_bits()));

    let mut ctx = frozen();
    ctx.exposure = 1.1;
    assert_eq!(bits(&ctx), (metered(&ctx), 0.5_f32.to_bits()));

    let mut ctx = frozen();
    ctx.backdrop = Backdrop::Black;
    assert_eq!(bits(&ctx), (1.3_f32.to_bits(), tray(&ctx)));

    let mut ctx = frozen();
    ctx.light_yaw += 0.1;
    assert_eq!(bits(&ctx), (metered(&ctx), tray(&ctx)));

    let mut ctx = frozen();
    ctx.env_map = Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3])));
    assert_eq!(ctx.effective_exposure().to_bits(), 1.0_f32.to_bits());
}

// ---- the editor's material across the other owners ----------------------------------

#[test]
fn the_editors_material_survives_a_library_row_that_is_deleted() {
    let mut ctx = RenderContext::default();
    claim_stone(&mut ctx, PlanesOwner::Editor { generation: 1 });
    "Sapphire".clone_into(&mut ctx.material_name);
    ctx.material_override = Some(GemMaterial::sapphire());

    claim_stone(&mut ctx, PlanesOwner::Catalogue { entry_id: 7 });
    ctx.material_name.clear();
    ctx.material_override = None;
    ctx.material_unresolved = Some("no material".to_string());
    ctx.dirty = false;

    let assert_given_back = |ctx: &RenderContext| {
        assert_eq!(ctx.material_name, "Sapphire");
        assert_eq!(ctx.material_override, Some(GemMaterial::sapphire()));
        assert!(ctx.material_unresolved.is_none());
        assert!(ctx.editor_material_stash.is_none());
    };
    claim_stone(&mut ctx, PlanesOwner::Builtin);
    assert_given_back(&ctx);
    assert!(ctx.dirty);
    claim_stone(&mut ctx, PlanesOwner::Editor { generation: 2 });
    assert_given_back(&ctx);
}

#[test]
fn a_row_after_a_row_keeps_the_first_kept_material() {
    let mut ctx = RenderContext::default();
    claim_stone(&mut ctx, PlanesOwner::Editor { generation: 1 });
    "Sapphire".clone_into(&mut ctx.material_name);
    claim_stone(&mut ctx, PlanesOwner::Catalogue { entry_id: 1 });
    "Ruby".clone_into(&mut ctx.material_name);
    assert!(ctx.claim_job_geometry(2, a_job_stone(Vec::new())));
    "Emerald".clone_into(&mut ctx.material_name);
    assert_eq!(
        ctx.editor_material_stash
            .as_ref()
            .map(|stash| stash.name.as_str()),
        Some("Sapphire")
    );
    assert_eq!(ctx.material_name, "Emerald");
    claim_stone(&mut ctx, PlanesOwner::Editor { generation: 2 });
    assert_eq!(ctx.material_name, "Sapphire");
    assert!(ctx.editor_material_stash.is_none());
}

#[test]
fn a_material_picked_on_a_row_stays_when_no_design_was_open() {
    let mut ctx = RenderContext::default();
    claim_stone(&mut ctx, PlanesOwner::Catalogue { entry_id: 1 });
    "Ruby".clone_into(&mut ctx.material_name);
    ctx.dirty = false;
    for generation in [1, 2] {
        assert!(ctx.editor_material_stash.is_none());
        claim_stone(&mut ctx, PlanesOwner::Editor { generation });
        assert!(ctx.editor_material_stash.is_none());
        assert_eq!(ctx.material_name, "Ruby");
        assert!(!ctx.dirty);
    }
}
