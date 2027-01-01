mod geometry_tests {
    use super::super::{geometry_label, show_geometry, show_no_geometry};
    use crate::{
        LibraryModel, MainWindow,
        gui::{
            batch::test_records::{angle_table_record, gem_record},
            editor::{CataloguePlanes, resolve_catalogue_planes},
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::model::{entry::FullDiagramRecord, frosting::StoredTierFrosting};
    use slint::ComponentHandle;

    const REBUILT: &str =
        "Reconstructed from the cutting instructions. Facet depths are approximate.";
    const NO_INSTRUCTIONS: &str = "The design has no usable cutting instructions.";
    const BAD_INSTRUCTIONS: &str = "The cutting instructions contain invalid gear or angle data.";

    fn resolved(change: impl FnOnce(&mut FullDiagramRecord)) -> CataloguePlanes {
        let mut full = angle_table_record();
        change(&mut full);
        resolve_catalogue_planes(&full)
    }

    #[test]
    fn the_label_says_how_far_the_stone_can_be_trusted() {
        let label = |planes: &CataloguePlanes| {
            let (measured, status) = geometry_label(planes);
            (measured, status.to_string())
        };
        assert_eq!(
            label(&resolve_catalogue_planes(&gem_record())),
            (true, String::new())
        );
        assert_eq!(label(&resolved(|_| {})), (false, REBUILT.to_owned()));
        assert_eq!(
            label(&resolved(|full| full.angle_settings.clear())),
            (false, format!("Approximate preview. {NO_INSTRUCTIONS}"))
        );
        assert_eq!(
            label(&resolved(
                |full| full.frosting = vec![StoredTierFrosting::whole(99)]
            )),
            (
                false,
                format!("{REBUILT} Facet finishes are not available.")
            )
        );
    }

    #[test]
    fn the_pane_says_what_the_picture_is() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            let shown = |planes: &CataloguePlanes| {
                let reason = show_geometry(&ui, planes);
                (
                    model.get_detail_geometry_measured(),
                    model.get_detail_geometry_ready(),
                    model.get_detail_geometry_failed(),
                    reason,
                )
            };
            assert_eq!(
                shown(&resolve_catalogue_planes(&gem_record())),
                (true, true, false, None)
            );
            assert_eq!(
                shown(&resolved(|full| full.angle_settings.clear())),
                (false, true, false, Some(NO_INSTRUCTIONS.to_owned()))
            );
            assert_eq!(
                shown(&resolved(|full| full.index_gear = Some("0".to_owned()))),
                (false, false, true, Some(BAD_INSTRUCTIONS.to_owned()))
            );

            show_no_geometry(&ui, "boom");
            assert!(!model.get_detail_geometry_ready());
            assert!(model.get_detail_geometry_failed());
            assert_eq!(
                model.get_detail_geometry_status().as_str(),
                "The 3D preview is unavailable."
            );
            assert_eq!(
                model.get_detail_status().as_str(),
                "Could not build the picture of this design: boom"
            );
        });
    }
}
