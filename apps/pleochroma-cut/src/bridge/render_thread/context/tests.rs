//! Tests for `RenderContext`'s plane-ownership arbitration, staleness check, custom
//! specific-gravity lookup, and the material-override resolution in
//! [`super::materials`].

use super::{DesignNames, JobStone, PlanesOwner, RemoteFlags, RenderContext};
use pleochroma::{
    geometry::cuts::StandardGemCuts, optics::materials::GemMaterial, render_setup::find_material,
};
use std::sync::Arc;

mod design_color;

// ---- PlanesOwner / claim_active_planes ------------------------

#[test]
fn builtin_is_the_default_owner_and_anything_may_claim_over_it() {
    let ctx = RenderContext::default();
    assert_eq!(ctx.planes_owner, PlanesOwner::Builtin);
    assert!(ctx.may_claim_active_planes(PlanesOwner::Catalogue { entry_id: 1 }));
    assert!(ctx.may_claim_active_planes(PlanesOwner::Editor { generation: 0 }));
}

#[test]
fn a_catalogue_claim_may_overwrite_an_editor_owner() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 3 },
    ));
    assert!(
        ctx.claim_active_planes(
            Arc::new(Vec::new()),
            None,
            PlanesOwner::Catalogue { entry_id: 42 },
        ),
        "an explicit Library selection must always be able to show its row"
    );
    assert_eq!(ctx.planes_owner, PlanesOwner::Catalogue { entry_id: 42 });
}

#[test]
fn a_library_pick_outlasts_a_solve_of_the_design_it_replaced_but_not_the_next_edit() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let generation = Arc::new(AtomicU64::new(7));
    let mut ctx = RenderContext {
        editor_generation: Some(Arc::clone(&generation)),
        ..RenderContext::default()
    };
    assert!(!ctx.library_took_over_since(7), "nothing was picked yet");
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 3 },
    ));
    assert_eq!(ctx.catalogue_over_generation, Some(7));
    // A background solve started at generation 7 (or earlier) finishes after the click.
    assert!(ctx.library_took_over_since(7));
    assert!(ctx.library_took_over_since(5));
    // The editor's next load or edit is generation 8: its solve takes the viewport back.
    generation.store(8, Ordering::Relaxed);
    assert!(!ctx.library_took_over_since(8));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 8 },
    ));
    assert_eq!(ctx.catalogue_over_generation, None);
    assert!(
        !ctx.library_took_over_since(7),
        "the editor owns the slot again"
    );
}

#[test]
fn a_stale_editor_generation_never_overwrites_a_newer_one() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 5 },
    ));
    // A background auto-solve started against generation 2 finishes late,
    // after a newer edit (generation 5) already landed -- it must not win.
    assert!(!ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 2 },
    ));
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 5 });
}

#[test]
fn a_newer_or_equal_editor_generation_may_overwrite_the_current_one() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 5 },
    ));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 5 },
    ));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 6 },
    ));
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 6 });
}

#[test]
fn two_catalogue_claims_freely_replace_each_other() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 1 },
    ));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 2 },
    ));
    assert_eq!(ctx.planes_owner, PlanesOwner::Catalogue { entry_id: 2 });
}

// ---- claim_active_planes and stone_width_mm ------------------
//
// The owner-change warning is a `tracing::warn!` with no test subscriber, so these tests
// check that a claim under the warning's condition is accepted or refused as usual and
// that `stone_width_mm` is never changed.

#[test]
fn a_zero_stone_width_claim_is_unaffected_by_an_owner_change() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 1 },
    ));
    assert_eq!(ctx.stone_width_mm, 0.0);
}

#[test]
fn a_nonzero_stone_width_survives_an_owner_change_the_claim_still_accepts() {
    let mut ctx = RenderContext {
        stone_width_mm: 6.5,
        ..RenderContext::default()
    };
    // A catalogue browse taking the slot from `Builtin` is accepted, and the claim never
    // resets `stone_width_mm` (see that field's doc comment).
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 9 },
    ));
    assert_eq!(ctx.stone_width_mm, 6.5);
}

#[test]
fn a_nonzero_stone_width_claim_for_the_same_owner_is_not_an_owner_change() {
    let mut ctx = RenderContext {
        stone_width_mm: 6.5,
        ..RenderContext::default()
    };
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 2 },
    ));
    assert_eq!(ctx.stone_width_mm, 6.5);
}

// --- traced_planes_are_stale ---

#[test]
fn traced_planes_match_the_generation_they_were_claimed_at() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 7 },
    ));
    assert!(!ctx.traced_planes_are_stale(7));
}

#[test]
fn traced_planes_are_stale_once_a_newer_edit_has_landed() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 7 },
    ));
    // An edit bumped `EditorState::generation` to 8, but nothing has
    // re-solved/re-claimed the slot yet -- the trace on screen is now for an
    // edit that no longer matches the live design.
    assert!(ctx.traced_planes_are_stale(8));
}

#[test]
fn a_finish_only_edit_carries_the_editor_claim_forward_without_going_stale() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 7 },
    ));
    assert!(ctx.restamp_editor_generation(8));
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 8 });
    assert!(!ctx.traced_planes_are_stale(8));
    // Never backwards, and never over a Library row's claim.
    assert!(!ctx.restamp_editor_generation(8));
    assert!(!ctx.restamp_editor_generation(3));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 3 },
    ));
    assert!(!ctx.restamp_editor_generation(9));
    assert_eq!(ctx.planes_owner, PlanesOwner::Catalogue { entry_id: 3 });
}

#[test]
fn a_slot_the_editor_has_never_owned_is_never_stale() {
    let ctx = RenderContext::default();
    assert_eq!(ctx.planes_owner, PlanesOwner::Builtin);
    assert!(!ctx.traced_planes_are_stale(1));

    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 3 },
    ));
    assert!(!ctx.traced_planes_are_stale(1));
}

#[test]
fn a_refused_claim_leaves_every_field_untouched() {
    let mut ctx = RenderContext::default();
    let original_planes = Arc::new(StandardGemCuts::emerald_cut());
    ctx.active_planes = Arc::clone(&original_planes);
    ctx.design_gear = Some((96, 0.5));
    ctx.planes_owner = PlanesOwner::Editor { generation: 10 };

    // Only a superseded editor write is refused (a Library selection may take the
    // slot over, see `may_claim_active_planes`): an auto-solve from generation 9
    // finishing after the user's edit at generation 10.
    let accepted = ctx.claim_active_planes(
        Arc::new(StandardGemCuts::standard_round_brilliant()),
        Some((64, 0.0)),
        PlanesOwner::Editor { generation: 9 },
    );

    assert!(!accepted);
    assert!(Arc::ptr_eq(&ctx.active_planes, &original_planes));
    assert_eq!(ctx.design_gear, Some((96, 0.5)));
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 10 });
}

// ---- custom_specific_gravity ---------------------------------

#[test]
fn default_context_has_no_custom_specific_gravity_entries() {
    let ctx = RenderContext::default();
    assert_eq!(
        ctx.custom_material_specific_gravity.as_slice(),
        [] as [(String, f64); 0]
    );
    assert_eq!(ctx.custom_specific_gravity("My Garnet"), None);
}

#[test]
fn custom_specific_gravity_finds_a_recorded_entry_case_insensitively() {
    let ctx = RenderContext {
        custom_material_specific_gravity: Arc::new(vec![("My Garnet".to_string(), 3.9)]),
        ..RenderContext::default()
    };
    assert_eq!(ctx.custom_specific_gravity("my garnet"), Some(3.9));
    assert_eq!(ctx.custom_specific_gravity("MY GARNET"), Some(3.9));
}

#[test]
fn custom_specific_gravity_is_none_for_an_unrecorded_name() {
    let ctx = RenderContext {
        custom_material_specific_gravity: Arc::new(vec![("My Garnet".to_string(), 3.9)]),
        ..RenderContext::default()
    };
    assert_eq!(ctx.custom_specific_gravity("Custom Diamond"), None);
}

// ---- custom_gem_data -----------------------------------------

#[test]
fn default_context_has_no_custom_gem_data() {
    let ctx = RenderContext::default();
    assert!(ctx.custom_material_gem_data.is_empty());
    assert_eq!(ctx.custom_gem_data("My Garnet"), None);
}

#[test]
fn custom_gem_data_finds_an_entry_case_insensitively() {
    let data = pleochroma_editor::material_reference::CustomGemData {
        cleavage: Some("Perfect basal".to_owned()),
        ..Default::default()
    };
    let ctx = RenderContext {
        custom_material_gem_data: Arc::new(vec![("My Garnet".to_string(), data.clone())]),
        ..RenderContext::default()
    };
    assert_eq!(ctx.custom_gem_data("my garnet"), Some(&data));
    assert_eq!(ctx.custom_gem_data("Custom Diamond"), None);
}

#[test]
fn the_base_material_is_the_override_else_the_name() {
    let quartz = GemMaterial::new_custom("Quartz-ish", 1.5442, 0.013, 0.0, [0.0; 3]);
    let mut garnet = GemMaterial::new_custom("My Garnet", 1.74, 0.02, 0.0, [0.0; 3]);
    garnet.zoning = GemMaterial::ametrine().zoning;
    let ctx = RenderContext {
        custom_materials: Arc::new(vec![garnet]),
        ..RenderContext::default()
    };

    for (name, override_material, base_name, host_name) in [
        ("Diamond", None, Some("Diamond"), Some("Diamond")),
        ("Diamond", Some(quartz), Some("Quartz-ish"), None),
        ("no such stone", None, None, None),
        ("my garnet", None, Some("My Garnet"), Some("My Garnet")),
    ] {
        let ctx = RenderContext {
            material_name: name.to_owned(),
            material_override: override_material,
            custom_materials: Arc::clone(&ctx.custom_materials),
            ..RenderContext::default()
        };
        let expected = ctx.material_override.as_ref().or_else(|| {
            base_name.and_then(|name| find_material(&ctx.custom_materials, name))
        });
        assert_eq!(ctx.base_material(), expected);
        assert_eq!(ctx.active_n_d().to_bits(), expected.map_or(0.0, |m| m.dispersion.n_d()).to_bits());
        assert_eq!(ctx.zoned_material(), name == "my garnet");
        assert_eq!(ctx.color_host().as_ref().map(|m| m.name.as_str()), host_name);
        assert_eq!(ctx.tinted_material_override(), ctx.material_override);
    }
}

// ---- Final-picture live transfer ---------------------------------------------------

/// A final-picture epoch turns `Both` into `RemoteOnly` (local pauses after the
/// handoff, the remote's display frames are the image); nothing else changes, and a
/// release clears the flag with the rest of the remote state.
#[test]
fn a_display_only_epoch_acts_as_remote_only_until_released() {
    use super::effective_live_target;
    use crate::settings::LiveComputeTarget::{Both, LocalOnly, RemoteOnly};
    assert_eq!(effective_live_target(Both, true), RemoteOnly);
    assert_eq!(effective_live_target(Both, false), Both);
    assert_eq!(effective_live_target(RemoteOnly, true), RemoteOnly);
    assert_eq!(effective_live_target(LocalOnly, true), LocalOnly);

    let mut ctx = RenderContext {
        remote: RemoteFlags {
            active: true,
            display_only: true,
            answered: true,
        },
        ..RenderContext::default()
    };
    assert_eq!(ctx.effective_live_target(), RemoteOnly);
    ctx.release_remote();
    assert!(!ctx.remote.display_only);
    assert_eq!(ctx.effective_live_target(), Both);
}

/// A failed remote picture restarts only a view that had stopped tracing here.
#[test]
fn a_failed_remote_picture_restarts_only_a_view_that_had_stopped() {
    let filled = |answered| RenderContext {
        dirty: false,
        remote: RemoteFlags {
            active: true,
            display_only: true,
            answered,
        },
        live_epoch: Some(Arc::new(crate::bridge::sample_cursor::LiveEpoch::new(4, 4, 16))),
        ..RenderContext::default()
    };
    for (answered, restarted) in [(false, false), (true, true)] {
        let mut ctx = filled(answered);
        ctx.release_failed_remote();
        assert_eq!(ctx.remote, RemoteFlags::default(), "{answered}");
        assert!(ctx.live_epoch.is_none(), "{answered}");
        assert_eq!(ctx.dirty, restarted, "{answered}");
    }
    let mut ctx = filled(false);
    ctx.release_remote();
    assert!(ctx.dirty);
}

#[test]
fn the_editors_material_survives_a_library_selection_and_comes_back() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    "Sapphire".clone_into(&mut ctx.material_name);
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Catalogue { entry_id: 7 },
    ));
    // The row resolves no material and refuses, as a Library selection may.
    ctx.material_name.clear();
    ctx.material_unresolved = Some("no material".to_string());
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 2 },
    ));
    assert_eq!(ctx.material_name, "Sapphire");
    assert!(ctx.material_unresolved.is_none());
    assert!(ctx.editor_material_stash.is_none());
}

// ---- PlanesOwner::Job / claim_job_geometry ---------------------------------------

fn a_job_stone(frosted: Vec<u32>) -> JobStone {
    JobStone {
        planes: Arc::new(StandardGemCuts::emerald_cut()),
        tools: Arc::new(Vec::new()),
        placements: Vec::new(),
        preform_planes: 0,
        frosted,
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        design: DesignNames {
            title: "Job design".to_string(),
            designer: "Cutter".to_string(),
            shape: "Emerald".to_string(),
            ri: "1.77".to_string(),
        },
    }
}

#[test]
fn a_job_claim_takes_the_slot_and_puts_the_frosted_planes_back() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_job_geometry(5, a_job_stone(vec![0, 2])));
    assert_eq!(ctx.planes_owner, PlanesOwner::Job { job_id: 5 });
    assert_eq!(ctx.active_frosted.as_slice(), [0, 2]);
    assert_eq!(
        ctx.active_planes.len(),
        StandardGemCuts::emerald_cut().len()
    );
    assert_eq!(ctx.design_gear, None);
    assert_eq!(
        ctx.job_design.as_ref().map(|d| d.title.as_str()),
        Some("Job design")
    );
}

#[test]
fn a_job_claim_restores_the_effects_the_claim_cleared() {
    let mut ctx = RenderContext::default();
    let mut stone = a_job_stone(Vec::new());
    stone.effects.facet_surfaces = vec![1, 2, 3];
    assert!(ctx.claim_job_geometry(5, stone));
    assert_eq!(ctx.scene_effects.facet_surfaces, vec![1, 2, 3]);
}

#[test]
fn another_owner_clears_the_job_design_names() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_job_geometry(5, a_job_stone(Vec::new())));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    assert!(ctx.job_design.is_none());
}

#[test]
fn a_late_editor_solve_cannot_replace_a_job_stone_silently() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let generation = Arc::new(AtomicU64::new(7));
    let mut ctx = RenderContext {
        editor_generation: Some(Arc::clone(&generation)),
        ..RenderContext::default()
    };
    assert!(ctx.claim_job_geometry(5, a_job_stone(Vec::new())));
    assert_eq!(ctx.catalogue_over_generation, Some(7));
    // A background solve that started at generation 7 or earlier finishes now: its caller
    // asks `library_took_over_since` and leaves the job stone alone.
    assert!(ctx.library_took_over_since(7));
    assert!(ctx.library_took_over_since(4));
    // The editor's next edit is a newer generation and takes the slot back on purpose.
    generation.store(8, Ordering::Relaxed);
    assert!(!ctx.library_took_over_since(8));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 8 },
    ));
    assert_eq!(ctx.catalogue_over_generation, None);
    assert!(!ctx.library_took_over_since(7));
}

#[test]
fn the_editors_material_survives_a_job_view_and_comes_back() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    "Sapphire".clone_into(&mut ctx.material_name);
    assert!(ctx.claim_job_geometry(5, a_job_stone(Vec::new())));
    // The job view writes its own material.
    "Ruby".clone_into(&mut ctx.material_name);
    ctx.material_unresolved = Some("job material".to_string());
    // A second job replaces the first without taking a new snapshot of the editor material.
    assert!(ctx.claim_job_geometry(6, a_job_stone(Vec::new())));
    assert!(ctx.claim_active_planes(
        Arc::new(Vec::new()),
        None,
        PlanesOwner::Editor { generation: 2 },
    ));
    assert_eq!(ctx.material_name, "Sapphire");
    assert!(ctx.material_unresolved.is_none());
    assert!(ctx.editor_material_stash.is_none());
}

// ---- claim_active_geometry: planes and concave tools move together -------------

fn a_ball() -> Arc<Vec<pleochroma::geometry::tool::ToolPrimitive>> {
    Arc::new(vec![pleochroma::geometry::tool::ToolPrimitive::ball(
        glam::Vec3::new(0.0, 0.3, 0.0),
        0.1,
    )])
}

#[test]
fn a_geometry_claim_replaces_planes_tools_and_placements_together() {
    let mut ctx = RenderContext::default();
    assert!(ctx.active_tools.is_empty(), "a default stone is convex");
    let tools = a_ball();
    assert!(ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::emerald_cut()),
        Arc::clone(&tools),
        vec![(1, 0)],
        0,
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    assert!(Arc::ptr_eq(&ctx.active_tools, &tools));
    assert_eq!(ctx.active_placements, vec![(1, 0)]);
}

#[test]
fn a_planes_only_claim_clears_the_previous_designs_tools() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::emerald_cut()),
        a_ball(),
        vec![(0, 0)],
        0,
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    // A catalogue row knows no tools: its stone is the flat one, not the editor's
    // design with the previous tool still cut into it.
    assert!(ctx.claim_active_planes(
        Arc::new(StandardGemCuts::standard_round_brilliant()),
        None,
        PlanesOwner::Catalogue { entry_id: 5 },
    ));
    assert_eq!(
        ctx.active_tools.as_slice(),
        [] as [pleochroma::geometry::tool::ToolPrimitive; 0]
    );
    assert_eq!(
        ctx.active_placements.len(),
        0,
        "a new design drops the old placements"
    );
}

#[test]
fn a_refused_geometry_claim_leaves_the_tools_untouched() {
    let mut ctx = RenderContext::default();
    let tools = a_ball();
    assert!(ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::emerald_cut()),
        Arc::clone(&tools),
        vec![(0, 0)],
        0,
        None,
        PlanesOwner::Editor { generation: 9 },
    ));
    assert!(!ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::standard_round_brilliant()),
        Arc::new(Vec::new()),
        Vec::new(),
        0,
        None,
        PlanesOwner::Editor { generation: 3 },
    ));
    assert!(Arc::ptr_eq(&ctx.active_tools, &tools));
    assert_eq!(ctx.active_placements, vec![(0, 0)]);
}

#[test]
fn re_claiming_a_planar_stone_keeps_the_same_empty_tool_arc_so_the_scene_identity_holds() {
    let mut ctx = RenderContext::default();
    let before = Arc::clone(&ctx.active_tools);
    // Every editor refresh claims again; a planar design must not look like a new scene
    // each time because the empty tool list was reallocated.
    assert!(ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::emerald_cut()),
        Arc::new(Vec::new()),
        Vec::new(),
        0,
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    assert!(Arc::ptr_eq(&ctx.active_tools, &before));
}

// ---- the preform count travels with the planes ------------------------------------

/// A claim with a preform count stores it with the planes, `active_stone` (the stone a
/// camera-follow `Reproject` carries) reads it back, a planes-only claim has none, a refused
/// claim leaves it alone, and a job stone carries its own.
#[test]
fn the_preform_count_travels_with_the_planes_into_the_stone_a_reproject_carries() {
    let mut ctx = RenderContext::default();
    assert!(ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::emerald_cut()),
        Arc::new(Vec::new()),
        Vec::new(),
        6,
        None,
        PlanesOwner::Editor { generation: 4 },
    ));
    assert_eq!(ctx.active_preform_planes, 6);
    let stone = crate::gui::render::picture_stone::active_stone(&ctx);
    assert_eq!(stone.preform_plane_count, 6);
    assert_eq!(stone.planes.len(), ctx.active_planes.len());

    // A refused (stale) claim changes neither the planes nor the count.
    assert!(!ctx.claim_active_geometry(
        Arc::new(StandardGemCuts::standard_round_brilliant()),
        Arc::new(Vec::new()),
        Vec::new(),
        2,
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    assert_eq!(ctx.active_preform_planes, 6);

    // A planes-only claim is a stone without a preform.
    assert!(ctx.claim_active_planes(
        Arc::new(StandardGemCuts::standard_round_brilliant()),
        None,
        PlanesOwner::Catalogue { entry_id: 2 },
    ));
    assert_eq!(ctx.active_preform_planes, 0);

    let mut job = a_job_stone(Vec::new());
    job.preform_planes = 3;
    assert!(ctx.claim_job_geometry(9, job));
    assert_eq!(ctx.active_preform_planes, 3);
    assert_eq!(
        crate::gui::render::picture_stone::active_stone(&ctx).preform_plane_count,
        3
    );
}
