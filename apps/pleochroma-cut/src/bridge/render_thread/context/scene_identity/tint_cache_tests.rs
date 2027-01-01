//! The frame's material is rebuilt only when the material generation moves.

use super::{
    super::{ViewColor, ViewFollows},
    *,
};
use glam::Vec3;
use pleochroma::renderer::engine::RenderEngine;
use pleochroma_rules::SourceText;

const YELLOW: [f32; 3] = [0.2, 0.4, 2.8];
const BLUE: [f32; 3] = [2.8, 0.4, 0.2];

fn tinted_ctx() -> RenderContext {
    RenderContext {
        material_name: "Sapphire".to_string(),
        view_body_color: Some(ViewColor::triple_only(YELLOW)),
        follows: ViewFollows {
            material_linked: false,
            ..ViewFollows::default()
        },
        ..Default::default()
    }
}

/// The frame snapshot's order: the scene generation first, then the shared material.
fn frame_material(ctx: &mut RenderContext) -> Option<Arc<GemMaterial>> {
    ctx.scene_generation();
    ctx.frame_material()
}

/// An override equal to the named material is no new scene, and the frame carries the value:
/// a later change of the list does not reach a picture that traces the override.
#[test]
fn an_override_equal_to_the_named_material_is_carried_by_the_frame() {
    let gem = |ri: f32| GemMaterial::new_custom("A", ri, 0.013, 0.0, [0.0; 3]);
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![gem(1.6)]),
        material_name: "A".to_string(),
        ..Default::default()
    };
    assert_eq!(frame_material(&mut ctx).as_deref(), Some(&gem(1.6)));
    ctx.material_override = Some(gem(1.6));
    assert_eq!(frame_material(&mut ctx).as_deref(), Some(&gem(1.6)));
    Arc::make_mut(&mut ctx.custom_materials)[0] = gem(1.9);
    assert_eq!(frame_material(&mut ctx).as_deref(), Some(&gem(1.6)));
}

/// No camera, size, engine or light value rebuilds the material: every answer is the first.
#[test]
fn turning_the_stone_builds_no_material() {
    let mut ctx = tinted_ctx();
    let first = frame_material(&mut ctx).expect("Sapphire resolves");
    let steps: [fn(&mut RenderContext); 10] = [
        |c| c.yaw += 0.1,
        |c| c.yaw += 0.1,
        |c| c.yaw += 0.1,
        |c| c.yaw += 0.1,
        |c| c.distance += 0.5,
        |c| c.distance += 0.5,
        |c| c.width = 640,
        |c| c.stone_pose.tilt_deg = 20.0,
        |c| c.engine.engine = RenderEngine::RayTraced,
        |c| c.light_yaw += 0.25,
    ];
    for (step, edit) in steps.into_iter().enumerate() {
        edit(&mut ctx);
        let next = frame_material(&mut ctx).expect("Sapphire resolves");
        assert!(Arc::ptr_eq(&first, &next), "step {step}");
    }
    assert_eq!(ctx.tint_builds(), 1);
    assert_eq!(ctx.material_generation(), 1);
}

/// An edit of the context and its name.
type NamedEdit = (&'static str, fn(&mut RenderContext));

/// Each edit the material depends on builds it once, and the value equals a fresh build.
#[test]
fn the_tinted_material_is_built_once_and_rebuilt_on_each_edit_it_depends_on() {
    let mut ctx = tinted_ctx();
    let first = frame_material(&mut ctx).expect("Sapphire resolves");
    for _ in 0..5 {
        let again = frame_material(&mut ctx).expect("Sapphire resolves");
        assert!(Arc::ptr_eq(&first, &again));
    }
    assert_eq!(ctx.tint_builds(), 1, "idle frames build nothing");

    let edits: [NamedEdit; 8] = [
        ("view color", |c| {
            c.view_body_color = Some(ViewColor::triple_only(BLUE));
        }),
        ("name", |c| c.material_name = "Diamond".to_string()),
        ("stone width", |c| c.stone_width_mm = 7.0),
        ("crystal axis", |c| c.c_axis_override = Some(Vec3::X)),
        ("override", |c| {
            c.material_override = Some(GemMaterial::new_custom(
                "Red",
                1.76,
                0.018,
                0.0,
                [0.1, 2.0, 2.0],
            ));
        }),
        ("no view color", |c| c.view_body_color = None),
        ("no override", |c| c.material_override = None),
        ("unknown name", |c| {
            c.material_name = "No Such Stone".to_string();
        }),
    ];
    for (builds, (name, edit)) in (2_u32..).zip(edits) {
        edit(&mut ctx);
        let got = frame_material(&mut ctx);
        assert_eq!(ctx.tint_builds(), builds, "{name}");
        let fresh = ctx
            .tinted_material_override()
            .or_else(|| ctx.base_material().cloned());
        assert_eq!(got.as_deref(), fresh.as_ref(), "{name}");
        match name {
            "no view color" => assert_eq!(got.as_deref(), ctx.material_override.as_ref()),
            "no override" => assert_eq!(got.as_deref(), Some(&GemMaterial::diamond())),
            "unknown name" => assert_eq!(got, None),
            _ => {}
        }
    }
}

/// The build counter and its increment are compiled for tests only.
#[test]
fn the_shipped_loop_counts_no_builds() {
    for (path, text) in [
        ("tint.rs", include_str!("tint.rs")),
        ("scene_identity.rs", include_str!("../scene_identity.rs")),
    ] {
        let source = SourceText::new(path, text).expect("a Rust file");
        assert!(
            source.code().contains("tint_builds"),
            "{path}: the premise"
        );
        assert!(
            !source
                .without_test_items(&[])
                .code()
                .contains("tint_builds"),
            "{path}"
        );
    }
}
