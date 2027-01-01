use super::{PushedScratch, ScratchGroup, ScratchGroups, record_value};
use crate::EditorSession;
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{Design, PreformShape, PreformSpec};
use std::cell::Cell;

const GROUPS: [ScratchGroup; 8] = [
    ScratchGroup::Material,
    ScratchGroup::Gear,
    ScratchGroup::Symmetry,
    ScratchGroup::Preform,
    ScratchGroup::PreformOffset,
    ScratchGroup::Girdle,
    ScratchGroup::Meta,
    ScratchGroup::Printed,
];

fn assert_only(groups: ScratchGroups, expected: ScratchGroup) {
    for group in GROUPS {
        assert_eq!(groups.changed(group), group == expected, "{group:?}");
    }
}

#[test]
fn a_first_push_reports_every_group_and_a_repeat_reports_none() {
    let design = EditorSession::fresh().design;
    let mut scratch = PushedScratch::default();
    let first = scratch.record(&design, None);
    assert_eq!(first, ScratchGroups::ALL);
    for group in GROUPS {
        assert!(first.changed(group), "{group:?}");
    }
    assert!(scratch.record(&design, None).is_empty());
}

#[test]
fn each_scratch_group_reports_changes_independently() {
    let mut design = EditorSession::fresh().design;
    let mut scratch = PushedScratch::default();
    scratch.record(&design, None);

    design.material.name = Some("Test quartz".to_owned());
    assert_only(scratch.record(&design, None), ScratchGroup::Material);
    design.meta.gear_teeth += 8;
    assert_only(scratch.record(&design, None), ScratchGroup::Gear);
    design.meta.symmetry_order += 1;
    assert_only(scratch.record(&design, None), ScratchGroup::Symmetry);
    design.meta.mirror = !design.meta.mirror;
    assert_only(scratch.record(&design, None), ScratchGroup::Symmetry);
    design.preform = PreformSpec::block(2.0, 1.0, 3.0);
    assert_only(scratch.record(&design, None), ScratchGroup::Preform);
    design.preform_y_offset = 0.25;
    assert_only(scratch.record(&design, None), ScratchGroup::PreformOffset);
    design.girdle_diameter_mm = Some(6.5);
    assert_only(scratch.record(&design, None), ScratchGroup::Girdle);
    design.girdle_diameter_mm = None;
    assert_only(scratch.record(&design, None), ScratchGroup::Girdle);
    assert!(scratch.record(&design, None).is_empty());
    design.meta.headers.push("Header".to_owned());
    assert_only(scratch.record(&design, None), ScratchGroup::Meta);
    design.meta.footnotes.push("Footnote".to_owned());
    assert_only(scratch.record(&design, None), ScratchGroup::Meta);
    design.meta.gear_index_offset = 0.5;
    assert_only(scratch.record(&design, None), ScratchGroup::Meta);
    assert!(scratch.record(&design, None).is_empty());
}

#[test]
fn the_printed_figures_are_a_group_of_their_own() {
    let mut design = EditorSession::fresh().design;
    let lw = |value| ExternalProportions {
        lw: Some(value),
        ..ExternalProportions::default()
    };
    let none = ExternalProportions::default();
    let mut scratch = PushedScratch::default();
    let first = scratch.record(&design, None);
    assert_eq!(first, ScratchGroups::ALL);
    assert!(first.changed(ScratchGroup::Printed));
    assert!(scratch.record(&design, None).is_empty());
    assert_only(
        scratch.record(&design, Some(&lw(1.05))),
        ScratchGroup::Printed,
    );
    assert!(scratch.record(&design, Some(&lw(1.05))).is_empty());
    assert_only(
        scratch.record(&design, Some(&lw(1.06))),
        ScratchGroup::Printed,
    );
    assert_only(scratch.record(&design, None), ScratchGroup::Printed);
    assert!(scratch.record(&design, Some(&none)).is_empty());
    design.meta.headers.push("Header".to_owned());
    assert_only(scratch.record(&design, None), ScratchGroup::Meta);
}

#[test]
fn a_changed_y_offset_reports_its_own_group() {
    let mut design = EditorSession::fresh().design;
    design.preform_y_offset = 0.0;
    let mut scratch = PushedScratch::default();
    scratch.record(&design, None);

    for offset in [-0.0, 0.25, 0.0] {
        design.preform_y_offset = offset;
        assert_only(scratch.record(&design, None), ScratchGroup::PreformOffset);
        assert!(scratch.record(&design, None).is_empty());
    }
}

#[test]
fn an_unchanged_push_clones_nothing() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Test quartz".to_owned());
    design.meta.headers = vec!["header".repeat(256); 8];
    design.meta.footnotes = vec!["footnote".repeat(256); 8];
    let planes = PreformSpec::block(2.0, 1.0, 3.0).planes();
    design.preform = PreformSpec::from_planes(planes, "Test rough".to_owned())
        .expect("block planes enclose a volume");

    let mut scratch = PushedScratch::default();
    assert_eq!(scratch.record(&design, None), ScratchGroups::ALL);
    let initial = owned_allocations(&scratch, &design);
    assert!(scratch.record(&design, None).is_empty());
    assert_eq!(owned_allocations(&scratch, &design), initial);

    design.meta.gear_teeth += 8;
    assert_only(scratch.record(&design, None), ScratchGroup::Gear);
    assert_eq!(owned_allocations(&scratch, &design), initial);
}

fn owned_allocations(scratch: &PushedScratch, design: &Design) -> [*const u8; 4] {
    let material = scratch.material.as_ref().expect("material recorded");
    let preform = scratch.preform.as_ref().expect("preform recorded");
    let headers = scratch.meta.headers.as_ref().expect("headers recorded");
    let footnotes = scratch.meta.footnotes.as_ref().expect("footnotes recorded");
    assert_eq!(material, &design.material);
    assert_eq!(preform, &design.preform);
    assert_eq!(headers, &design.meta.headers);
    assert_eq!(footnotes, &design.meta.footnotes);
    let PreformShape::Planes(planes) = &preform.shape else {
        panic!("recorded preform must be a plane set");
    };
    [
        material.name.as_ref().expect("named material").as_ptr(),
        planes.source.as_ptr(),
        headers[0].as_ptr(),
        footnotes[0].as_ptr(),
    ]
}

#[test]
fn an_unchanged_slot_does_not_make_even_a_temporary_clone() {
    struct Counted<'a>(&'a Cell<u32>);

    impl Clone for Counted<'_> {
        fn clone(&self) -> Self {
            self.0.set(self.0.get() + 1);
            Self(self.0)
        }
    }

    impl PartialEq for Counted<'_> {
        fn eq(&self, other: &Self) -> bool {
            std::ptr::eq(self.0, other.0)
        }
    }

    let clones = Cell::new(0);
    let value = Counted(&clones);
    let mut slot = None;
    assert!(record_value(&mut slot, &value));
    assert_eq!(clones.get(), 1);
    assert!(!record_value(&mut slot, &value));
    assert_eq!(clones.get(), 1);
}
