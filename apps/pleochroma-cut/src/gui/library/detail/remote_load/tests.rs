mod reply_is_current_tests {
    use super::super::{LibrarySource, reply_is_current};
    use crate::settings::WorkerSettings;

    fn worker(address: &str) -> WorkerSettings {
        WorkerSettings {
            address: address.to_string(),
            ..WorkerSettings::default()
        }
    }

    #[test]
    fn current_seq_and_matching_remote_source_is_current() {
        let source = LibrarySource::Remote(worker("10.0.0.5:9443"));
        assert!(reply_is_current(true, &source, &source));
    }

    #[test]
    fn a_superseded_seq_is_never_current_even_with_a_matching_source() {
        let source = LibrarySource::Remote(worker("10.0.0.5:9443"));
        assert!(!reply_is_current(false, &source, &source));
    }

    #[test]
    fn switching_to_local_before_the_reply_lands_is_never_current() {
        let request_source = LibrarySource::Remote(worker("10.0.0.5:9443"));
        assert!(!reply_is_current(
            true,
            &request_source,
            &LibrarySource::Local
        ));
    }

    #[test]
    fn switching_to_a_different_remote_worker_before_the_reply_lands_is_never_current() {
        let request_source = LibrarySource::Remote(worker("10.0.0.5:9443"));
        let current_source = LibrarySource::Remote(worker("10.0.0.6:9443"));
        assert!(!reply_is_current(true, &request_source, &current_source));
    }

    #[test]
    fn a_stale_seq_and_a_moved_source_together_are_still_never_current() {
        let request_source = LibrarySource::Remote(worker("10.0.0.5:9443"));
        assert!(!reply_is_current(
            false,
            &request_source,
            &LibrarySource::Local
        ));
    }
}

mod stage_tests;

mod one_stone_tests {
    use super::super::full_record;
    use crate::gui::{
        batch::test_records::{angle_table_record, concave_rows, design_file_text},
        editor::{CataloguePlanesSource, resolve_catalogue_planes_with_frosting},
    };
    use pleochroma::geometry::ToolPrimitive;
    use pleochroma_cut_core::{Design, material::MaterialSelection};
    use pleochroma_net::library::{AngleSettingWire, DesignRecord, FrostedTierWire};
    use pleochroma_vault::model::{
        entry::FullDiagramRecord, file::AttachedFile, frosting::StoredTierFrosting,
    };

    /// `full` as a remote library sends it, without attachments.
    pub(super) fn wire_record(full: &FullDiagramRecord) -> DesignRecord {
        DesignRecord {
            entry_id: full.entry_id,
            title: full.title.clone(),
            url: full.url.clone(),
            design_id: full.design_id.clone(),
            page_url: full.page_url.clone(),
            diagram_image_name: full.diagram_image_name.clone(),
            diagram_image_data: full.diagram_image_data.clone(),
            competition_diagram: full.competition_diagram.clone(),
            lw_ratio: full.lw_ratio.clone(),
            refractive_index: full.refractive_index.clone(),
            index_gear: full.index_gear.clone(),
            volume: full.volume.clone(),
            facets_count: full.facets_count.clone(),
            shape: full.shape.clone(),
            designer_info: full.designer_info.clone(),
            angle_settings: full
                .angle_settings
                .iter()
                .map(|row| AngleSettingWire {
                    order_index: row.order_index,
                    facet: row.facet.clone(),
                    angle: row.angle.clone(),
                    index: row.index.clone(),
                    notes: row.notes.clone(),
                    tool_line: row.tool_line.clone(),
                    tool: row.tool.clone(),
                })
                .collect(),
            attachments: Vec::new(),
            preview_material: None,
            hw_ratio: full.hw_ratio.clone(),
            tw_ratio: full.tw_ratio.clone(),
            uw_ratio: full.uw_ratio.clone(),
            pw_ratio: full.pw_ratio.clone(),
            cw_ratio: full.cw_ratio.clone(),
            symmetry_order: full.symmetry_order.clone(),
            mirror_symmetry: full.mirror_symmetry,
            designer: full.designer.clone(),
            source_citation: full.source_citation.clone(),
            pdf_file: full.pdf_file.clone(),
            gem_file: full.gem_file.clone(),
            shape_category: full.shape_category.clone(),
            version: [1; 32],
            frosting: full
                .frosting
                .iter()
                .map(|tier| FrostedTierWire {
                    tier: tier.tier,
                    facets: tier.facets.clone(),
                })
                .collect(),
            concave_tiers: 0,
            concave_facets: 0,
        }
    }

    #[test]
    fn a_remote_record_resolves_to_the_stone_of_the_same_stored_record() {
        let mut full = angle_table_record();
        full.angle_settings
            .extend(concave_rows(&Design::concave_fixture()));
        full.frosting = vec![StoredTierFrosting::whole(0)];
        let file = AttachedFile {
            name: "flat.psdd".to_owned(),
            url: String::new(),
            content: design_file_text(MaterialSelection::none(), None, None).into_bytes(),
        };

        for attached in [None, Some(file)] {
            let mut local = full.clone();
            local.attached_files = attached.clone().into_iter().collect();
            let remote = full_record(&wire_record(&full), attached.clone());
            let (stored, stored_frosted) = resolve_catalogue_planes_with_frosting(&local);
            let (sent, sent_frosted) = resolve_catalogue_planes_with_frosting(&remote);

            assert_eq!(sent.planes, stored.planes);
            assert_eq!(sent.gear_teeth, stored.gear_teeth);
            assert_eq!(
                sent.gear_index_offset.to_bits(),
                stored.gear_index_offset.to_bits()
            );
            assert_eq!(sent.render_placements, stored.render_placements);
            assert_eq!(sent_frosted, stored_frosted);
            assert_eq!(
                bytemuck::cast_slice::<ToolPrimitive, u8>(&sent.render_tools),
                bytemuck::cast_slice::<ToolPrimitive, u8>(&stored.render_tools)
            );
            if attached.is_some() {
                assert_eq!(stored.source, CataloguePlanesSource::DesignFile);
                assert_eq!(sent.source, CataloguePlanesSource::DesignFile);
            } else {
                assert_ne!(sent.render_tools, [] as [ToolPrimitive; 0]);
            }
        }
    }
}
