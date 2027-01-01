//! The name the design's material link hands to the view.

use super::*;

#[test]
fn the_link_answers_the_traced_name_and_nothing_for_a_refusal() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<ViewportModel>()
            .set_viewport_material_linked(true);
        let design = custom_colored_sapphire();
        let stone = traced_stone(&design, &[]);
        let mut ctx = RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 1 },
            ..RenderContext::default()
        };
        let name = sync_viewport_material_link(&ui, &mut ctx, &design, &stone);
        assert_eq!(name.as_deref(), Some(ctx.material_name.as_str()));
        assert_eq!(name.as_deref(), Some("Sapphire"));
        let refused = Err("No such material.".to_owned());
        assert_eq!(
            sync_viewport_material_link(&ui, &mut ctx, &design, &refused),
            Some(String::new())
        );
        crate::gui::window_local::release_all();
    });
}
