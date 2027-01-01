//! Tests of the platform-free plan job and the design store it reads.

use super::{run::run_job_with, *};
use crate::{
    design::Design,
    preform::PreformSpec,
    rough_plan::{
        Axis, BarCut, BoxFace, CutOrder, CutPlan, PlanHooks, PlanProgress, PrimitivePose,
        PrimitiveShape, RoughBase, RoughCut, RoughMesh, SlabCut,
        fit::StonePose,
        import_mesh,
        measure::{DesignMeasure, measure_planes, measuring_planes},
        mesh_io::{
            fixtures::{C_SHAPE_OBJ, CUBE_OBJ},
            parse_obj_mesh,
        },
        orientation::PlanSettingsOverrides,
        plan_with, primitive_mesh,
        saved::convert::locked_tail,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_formats::asc::parse_asc;
use pleochroma_vault::{
    model::{
        solid_extents::{SolidExtents, SolidExtentsSource, StoredSolidExtents},
        solid_hull::SolidHull,
    },
    test_designs::{self, TestDesign},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicUsize, Ordering},
};

/// A [`DesignStore`] over maps: the measured designs a job reads.
pub(super) struct MemoryStore {
    pub(super) stored: BTreeMap<i64, StoredSolidExtents>,
    pub(super) hulls: BTreeMap<i64, SolidHull>,
    pub(super) materials: BTreeMap<String, GemMaterial>,
}

impl MemoryStore {
    /// A store holding nothing.
    fn empty() -> Self {
        Self {
            stored: BTreeMap::new(),
            hulls: BTreeMap::new(),
            materials: BTreeMap::new(),
        }
    }

    /// A store holding `measures` under the ids 1, 2, ... in order.
    fn from_measures(measures: &[DesignMeasure]) -> (Self, Vec<i64>) {
        let mut store = Self::empty();
        let mut ids = Vec::with_capacity(measures.len());
        for (index, measure) in measures.iter().enumerate() {
            let id = i64::try_from(index).expect("a small count") + 1;
            ids.push(id);
            store.stored.insert(id, measure.stored);
            if let Some(hull) = &measure.hull {
                store.hulls.insert(id, hull.clone());
            }
        }
        (store, ids)
    }
}

impl DesignStore for MemoryStore {
    fn measures(&self, ids: &[i64]) -> Result<StoredMeasures<'_>, String> {
        let stored = ids
            .iter()
            .filter_map(|id| self.stored.get(id).map(|row| (*id, *row)))
            .collect();
        let hulls = ids
            .iter()
            .filter_map(|id| self.hulls.get(id).map(|hull| (*id, hull.clone())))
            .collect();
        Ok(owned_measures(stored, hulls))
    }

    fn measure_now(&self, id: i64) -> Option<StoredMeasures<'static>> {
        let row = *self.stored.get(&id)?;
        let mut hulls = BTreeMap::new();
        if let Some(hull) = self.hulls.get(&id) {
            hulls.insert(id, hull.clone());
        }
        Some(owned_measures(BTreeMap::from([(id, row)]), hulls))
    }

    fn material(&self, name: &str) -> Option<GemMaterial> {
        GemMaterial::by_name(name).or_else(|| self.materials.get(name).cloned())
    }
}

/// Hooks that never stop the plan and ignore every event.
pub(super) struct SilentHooks;

impl PlanHooks for SilentHooks {
    fn event(&self, _event: PlanProgress) -> bool {
        true
    }

    fn should_stop(&self) -> bool {
        false
    }

    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// Hooks that ask the plan to stop from its first step.
pub(super) struct StopHooks;

impl PlanHooks for StopHooks {
    fn event(&self, _event: PlanProgress) -> bool {
        false
    }

    fn should_stop(&self) -> bool {
        true
    }

    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// The three published designs of the job tests, measured through the design measuring rule;
/// `None` (skip) without the design library.
fn measured_test_designs() -> Option<Vec<DesignMeasure>> {
    let texts = test_designs::all(&[
        TestDesign::Octahedron,
        TestDesign::MiniSquareBarion4,
        TestDesign::SixMainHiliteLb,
    ])?;
    let mut measured = Vec::with_capacity(texts.len());
    for text in texts {
        let schedule = parse_asc(&text).expect("the design parses");
        let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
        let design = Design::from_asc_schedule(preform, &schedule);
        let measuring = measuring_planes(&design).expect("the design solves");
        let measure = measure_planes(
            SolidExtentsSource::DesignFile,
            measuring.preform_plane_count,
            &measuring.planes,
            &measuring.tools,
        )
        .expect("the measurement finishes");
        measured.push(measure);
    }
    Some(measured)
}

/// A job for a 20 x 15 x 10 mm block and the candidate `ids`, up to three designs.
pub(super) fn block_job(ids: Vec<i64>) -> PlanJob {
    PlanJob {
        ids,
        model: RoughModel::new(
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 15.0,
                z_mm: 10.0,
            },
            Vec::new(),
        ),
        settings: PlanSettings {
            max_designs: 3,
            ..PlanSettings::default()
        },
        material_name: String::new(),
        overrides: PlanSettingsOverrides::default(),
        locked: Vec::new(),
    }
}

#[test]
fn one_lane_and_four_lanes_plan_the_same_layouts() {
    let Some(measures) = measured_test_designs() else {
        return;
    };
    let (store, ids) = MemoryStore::from_measures(&measures);
    let job = block_job(ids);
    let one = run_job(&job, &store, 1, &SilentHooks).expect("a valid block plans");
    let four = run_job(&job, &store, 4, &SilentHooks).expect("a valid block plans");
    assert!(
        !one.layouts.is_empty(),
        "the block fits stones of the measured designs"
    );
    assert_eq!(one, four, "the lane count changes nothing");
}

#[test]
fn a_locked_stone_stays_in_every_layout() {
    let Some(measures) = measured_test_designs() else {
        return;
    };
    let (store, ids) = MemoryStore::from_measures(&measures);
    let first = run_job(&block_job(ids.clone()), &store, 1, &SilentHooks).expect("the block plans");
    let best = first.layouts.first().expect("the block fits a stone");
    let locked = best.stones.first().copied().expect("a layout holds stones");
    let mut job = block_job(ids);
    job.locked = vec![locked];
    let again = run_job(&job, &store, 1, &SilentHooks).expect("the block plans around the lock");
    assert!(
        !again.layouts.is_empty(),
        "the rest of the block still fits stones"
    );
    for layout in &again.layouts {
        assert!(
            layout.stones.contains(&locked),
            "every layout lists the locked stone"
        );
        assert!(
            layout.stones.iter().any(|stone| {
                stone.entry_id == locked.entry_id && stone.piece_origin_mm == locked.piece_origin_mm
            }),
            "the locked stone keeps its piece"
        );
    }
}

#[test]
fn a_stopped_plan_says_so() {
    let mut store = MemoryStore::empty();
    store.stored.insert(
        1,
        StoredSolidExtents {
            extents: Some(SolidExtents {
                width_caliper: 4.0,
                length_caliper: 6.0,
                width_axis: 4.0,
                length_axis: 6.0,
                height: 3.0,
                volume: 60.0,
            }),
            source: SolidExtentsSource::DesignFile,
        },
    );
    let mut job = block_job(vec![1]);
    job.settings = PlanSettings::default();
    let run = run_job(&job, &store, 1, &StopHooks).expect("a stopped plan is not an error");
    assert!(run.stopped, "the plan says it was stopped");
    assert_eq!(run.layouts, [] as [RoughLayout; 0]);
}

fn sample_stone(carat: f64) -> PlacedStone {
    PlacedStone {
        entry_id: 7,
        piece_origin_mm: [0.1, 0.2, 1.0 / 3.0],
        piece_size_mm: [4.5, 3.25, 0.1 + 0.2],
        stone_size_mm: [4.25, 3.0, 1.75],
        table_axis: Axis::Y,
        carat,
        volume_mm3: carat * 200.0 / 2.65,
        pose: StonePose {
            center_mm: [2.25, 1.5, 0.875],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 0.5,
        },
    }
}

fn sample_layout() -> RoughLayout {
    RoughLayout {
        cut_order: CutOrder::Zyx,
        stones: vec![sample_stone(0.75)],
        cut_plan: CutPlan {
            slabs: vec![SlabCut {
                thickness_mm: 4.5,
                bars: vec![BarCut {
                    width_mm: 3.25,
                    pieces_mm: vec![0.3, 1.7],
                }],
            }],
        },
        total_carat: 0.75,
        total_volume_mm3: 0.75 * 200.0 / 2.65,
        yield_fraction: 0.125,
        exact_fit: false,
    }
}

fn round_trip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let text = serde_json::to_string(value).expect("serialises");
    serde_json::from_str(&text).expect("deserialises")
}

#[test]
fn layouts_cross_serde_exactly() {
    let layout = sample_layout();
    assert_eq!(
        round_trip(&layout),
        layout,
        "a layout crosses serde unchanged"
    );

    let block = RoughModel::new(
        RoughBase::Block {
            x_mm: 20.0,
            y_mm: 15.0,
            z_mm: 10.0,
        },
        vec![
            RoughCut::Edge {
                faces: [BoxFace::Top, BoxFace::Front],
                setbacks_mm: [3.0, 4.0],
            },
            RoughCut::Corner {
                faces: [BoxFace::Top, BoxFace::Front, BoxFace::Right],
                setbacks_mm: [2.0, 3.0, 4.0],
            },
            RoughCut::Face {
                normal: [0.0, 1.0, 0.0],
                depth_mm: 1.5,
            },
        ],
    );
    assert_eq!(
        round_trip(&block),
        block,
        "a cut block crosses serde unchanged"
    );

    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("the cube parses");
    let mesh = RoughMesh::new(&points, &triangles).expect("the cube is a closed mesh");
    assert_eq!(
        round_trip(&mesh),
        mesh,
        "a rough mesh crosses serde unchanged"
    );

    let (base, note) = import_mesh(&points, &triangles).expect("the cube imports");
    assert_eq!(note, None);
    let mesh_rough = RoughModel::new(base, Vec::new());
    assert_eq!(
        round_trip(&mesh_rough),
        mesh_rough,
        "a mesh rough crosses serde unchanged"
    );
}

/// Box-only designs 1, 2 and 3 (no outlines, so no design library is needed).
pub(super) fn box_designs() -> MemoryStore {
    let mut store = MemoryStore::empty();
    for (id, width, length) in [(1_i64, 4.0, 4.0), (2, 4.0, 6.0), (3, 5.0, 5.0)] {
        store.stored.insert(
            id,
            StoredSolidExtents {
                extents: Some(SolidExtents {
                    width_caliper: width,
                    length_caliper: length,
                    width_axis: width,
                    length_axis: length,
                    height: 3.0,
                    volume: 0.5 * width * length * 3.0,
                }),
                source: SolidExtentsSource::DesignFile,
            },
        );
    }
    store
}

/// The box designs plan the same on one lane and on four, without the design library. Fails
/// when the lane count changes a layout or its order.
#[test]
fn one_lane_and_four_lanes_plan_the_same_box_layouts() {
    let store = box_designs();
    let job = block_job(vec![1, 2, 3]);
    let one = run_job(&job, &store, 1, &SilentHooks).expect("a valid block plans");
    let four = run_job(&job, &store, 4, &SilentHooks).expect("a valid block plans");
    assert!(
        !one.layouts.is_empty(),
        "the block fits stones of the boxes"
    );
    assert_eq!(one, four, "the lane count changes nothing");
}

/// A stone of design 1 locked in the corner of the block of [`block_job`].
pub(super) fn corner_lock() -> PlacedStone {
    PlacedStone {
        entry_id: 1,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [6.0, 6.0, 5.0],
        stone_size_mm: [5.6, 5.6, 4.6],
        table_axis: Axis::Y,
        carat: 0.5,
        volume_mm3: 37.0,
        pose: StonePose {
            center_mm: [3.0, 3.0, 2.5],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        },
    }
}

/// A job of the candidates `ids` with design 1 locked, two design slots and four stones.
pub(super) fn locked_job(ids: Vec<i64>) -> PlanJob {
    let mut job = block_job(ids);
    job.settings.max_designs = 2;
    job.settings.max_stones = 4;
    job.locked = vec![corner_lock()];
    job
}

/// When every layout of the first search is over the design cap with
/// the lock, a second real search runs with one slot less and its layouts, with the locked
/// stone, are within the cap. It fails when the second search is skipped: one call is
/// recorded and no layout is left.
#[test]
fn an_over_cap_first_search_runs_the_reduced_search_with_the_lock() {
    let store = box_designs();
    let job = locked_job(vec![2, 3]);
    // The forced first answer: designs 2 and 3 beside the locked design 1 are three of two.
    let mut over_cap = sample_layout();
    over_cap.stones = [2, 3]
        .map(|entry_id| PlacedStone {
            entry_id,
            ..sample_stone(0.5)
        })
        .to_vec();
    let mut slots = Vec::new();
    let run = run_job_with(&job, &store, 1, &SilentHooks, &mut |input| {
        slots.push(input.settings.max_designs);
        if slots.len() == 1 {
            Some(vec![over_cap.clone()])
        } else {
            plan_with(input, 1, &SilentHooks)
        }
    })
    .expect("the block plans around the lock");

    assert_eq!(
        slots,
        [2, 1],
        "the second search gets the slots the lock leaves"
    );
    assert!(run.reduced);
    assert!(run.layouts_omitted);
    assert_eq!(run.locked_only, None);
    assert!(!run.layouts.is_empty(), "the reduced search finds layouts");
    for layout in &run.layouts {
        let kept = layout
            .stones
            .iter()
            .filter(|stone| **stone == corner_lock())
            .count();
        assert_eq!(kept, 1, "the locked stone is listed once");
        let designs: BTreeSet<i64> = layout.stones.iter().map(|stone| stone.entry_id).collect();
        assert_eq!(
            designs.len(),
            2,
            "the lock and one planned design: {designs:?}"
        );
        assert!(designs.contains(&1));
        assert!(
            (2..=4).contains(&layout.stones.len()),
            "{}",
            layout.stones.len()
        );
    }
}

/// The control, a first search whose layouts fit with the lock is
/// not searched again.
#[test]
fn a_first_search_within_the_cap_is_not_repeated() {
    let store = box_designs();
    let job = locked_job(vec![2]);
    let mut slots = Vec::new();
    let run = run_job_with(&job, &store, 1, &SilentHooks, &mut |input| {
        slots.push(input.settings.max_designs);
        plan_with(input, 1, &SilentHooks)
    })
    .expect("the block plans around the lock");

    assert_eq!(slots, [2]);
    assert!(!run.reduced);
    assert_ne!(run.layouts.len(), 0);
    assert!(
        run.layouts
            .iter()
            .all(|layout| layout.stones.contains(&corner_lock()))
    );
}

/// The `excluded` count of a job is the designs with rows that cannot be planned with, and a
/// plan with no usable design answers without layouts rather than failing.
#[test]
fn designs_without_usable_figures_are_counted_and_plan_nothing() {
    let mut store = MemoryStore::empty();
    store.stored.insert(
        1,
        StoredSolidExtents {
            extents: None,
            source: SolidExtentsSource::Unbounded,
        },
    );
    store.stored.insert(
        2,
        StoredSolidExtents {
            extents: Some(SolidExtents {
                width_caliper: 4.0,
                length_caliper: 6.0,
                width_axis: 4.0,
                length_axis: 6.0,
                height: 3.0,
                volume: 60.0,
            }),
            source: SolidExtentsSource::AngleTable,
        },
    );
    let job = block_job(vec![1, 2, 3]);
    let run = run_job(&job, &store, 1, &SilentHooks).expect("nothing plannable is not an error");
    assert_eq!(run.designs, 0);
    assert_eq!(run.layouts, [] as [RoughLayout; 0]);
    assert_eq!(run.skipped.excluded, 2, "both rows cannot be planned with");
    assert_eq!(run.skipped.unmeasured, 1, "id 3 has no row at all");
}

/// Hooks that count `arm_deadline` and end the plan at its second event. The first event (`Pareto`)
/// comes before the point where the pipeline arms a deadline and the second one after it, so no plan
/// runs long.
#[derive(Default)]
struct ArmCount {
    armed: AtomicUsize,
    events: AtomicUsize,
}

impl PlanHooks for ArmCount {
    fn event(&self, _event: PlanProgress) -> bool {
        self.events.fetch_add(1, Ordering::Relaxed) == 0
    }

    fn should_stop(&self) -> bool {
        self.events.load(Ordering::Relaxed) > 1
    }

    fn arm_deadline(&self) {
        self.armed.fetch_add(1, Ordering::Relaxed);
    }

    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// The rough of the scan `obj`.
fn scan_of(obj: &str) -> RoughModel {
    let (points, triangles) = parse_obj_mesh(obj).expect("the fixture parses");
    let (base, _) = import_mesh(&points, &triangles).expect("the fixture imports");
    RoughModel::new(base, Vec::new())
}

/// The block of [`block_job`] with one sphere inclusion.
fn block_with_a_sphere() -> RoughModel {
    let sphere = primitive_mesh(
        PrimitiveShape::Sphere { radius_mm: 1.0 },
        PrimitivePose::at([10.0, 7.5, 5.0]),
    )
    .expect("a sphere builds");
    block_job(Vec::new())
        .model
        .with_inclusions_added(&[sphere], 0.0)
        .expect("the sphere is inside the block")
}

/// The rule a form asks and the pipeline's own choice to arm the deadline are the same for every
/// kind of rough.
#[test]
fn the_deadline_is_armed_exactly_for_the_plans_that_obey_the_limit() {
    let block = block_job(vec![1, 2, 3]);
    let mut cut = block.clone();
    cut.model.cuts.push(RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [3.0, 4.0],
    });
    let with_model = |model: RoughModel| PlanJob {
        model,
        ..block.clone()
    };
    let rows = [
        ("block", block.clone(), false),
        ("block with an edge cut", cut, false),
        ("block with a sphere", with_model(block_with_a_sphere()), true),
        ("convex scan", with_model(scan_of(CUBE_OBJ)), false),
        ("scan with a notch", with_model(scan_of(C_SHAPE_OBJ)), true),
        ("locked block", locked_job(vec![2, 3]), true),
    ];
    for (what, job, expected) in rows {
        let hooks = ArmCount::default();
        let run = run_job(&job, &box_designs(), 1, &hooks).expect("the job runs");
        let armed = hooks.armed.load(Ordering::Relaxed);
        assert_eq!(armed > 0, expected, "{what}");
        assert_eq!(
            obeys_time_limit(&job.model, !job.locked.is_empty()),
            expected,
            "{what}"
        );
        assert!(run.stopped, "{what}: the hooks end the plan");
        if expected {
            assert_eq!(armed, 1, "{what}");
        }
    }
}

/// `RoughModel::has_mesh` answers as `RoughModel::mesh` does, for each kind of base.
#[test]
fn a_rough_has_a_mesh_with_inclusions_or_as_a_scan_that_is_not_convex() {
    let rows = [
        (block_job(Vec::new()).model, false),
        (block_with_a_sphere(), true),
        (scan_of(CUBE_OBJ), false),
        (scan_of(C_SHAPE_OBJ), true),
    ];
    for (model, expected) in rows {
        assert_eq!(model.has_mesh(), expected, "{model:?}");
        assert_eq!(model.has_mesh(), model.mesh().is_some(), "{model:?}");
    }
}

/// A layout of one saw piece and the `extra` stones listed after it as its locked tail.
fn sawn_layout(extra: &[PlacedStone]) -> RoughLayout {
    let mut layout = sample_layout();
    layout.cut_plan.slabs = vec![SlabCut {
        thickness_mm: 4.5,
        bars: vec![BarCut {
            width_mm: 3.25,
            pieces_mm: vec![0.3],
        }],
    }];
    append_locked(&mut layout, extra, None);
    layout
}

/// A stone of `carat` whose volume is ten times its carat, for totals that are easy to add.
fn round_stone(carat: f64) -> PlacedStone {
    PlacedStone {
        volume_mm3: carat * 10.0,
        ..sample_stone(carat)
    }
}

/// Two saw pieces with a stone each, in a rough of 100 mm^3.
fn two_piece_layout() -> RoughLayout {
    RoughLayout {
        stones: vec![round_stone(1.0), round_stone(2.0)],
        total_carat: 3.0,
        total_volume_mm3: 30.0,
        yield_fraction: 0.3,
        ..sample_layout()
    }
}

#[test]
fn stones_beyond_the_saw_plan_are_the_locked_ones() {
    let mut layout = two_piece_layout();
    assert_eq!(locked_tail(&layout), 0);
    append_locked(&mut layout, &[round_stone(0.5)], Some(100.0));
    assert_eq!(locked_tail(&layout), 1);
    assert_eq!(layout.stones.len(), 3);
    let mut exact = two_piece_layout();
    exact.exact_fit = true;
    exact.stones.truncate(1);
    assert_eq!(locked_tail(&exact), 0);
    exact.stones.push(round_stone(1.0));
    assert_eq!(locked_tail(&exact), 1);
}

#[test]
fn a_locked_stone_counts_in_the_totals_and_the_yield() {
    let mut layout = two_piece_layout();
    append_locked(&mut layout, &[round_stone(0.5)], Some(100.0));
    assert!((layout.total_carat - 3.5).abs() < 1e-12);
    assert!((layout.total_volume_mm3 - 35.0).abs() < 1e-12);
    assert!((layout.yield_fraction - 0.35).abs() < 1e-12);
    // Nothing to append changes nothing.
    let before = layout.clone();
    append_locked(&mut layout, &[], Some(100.0));
    assert_eq!(layout, before);
}

#[test]
fn without_a_rough_volume_the_yield_follows_the_volume() {
    let mut layout = two_piece_layout();
    append_locked(&mut layout, &[round_stone(3.0)], None);
    // The volume doubled, so the yield did.
    assert!((layout.yield_fraction - 0.6).abs() < 1e-12);
}

#[test]
fn a_replaced_stone_is_recounted() {
    let mut layout = two_piece_layout();
    assert!(replace_stone(&mut layout, 1, round_stone(4.0), Some(100.0)));
    assert!((layout.total_carat - 5.0).abs() < 1e-12);
    assert!(!replace_stone(
        &mut layout,
        9,
        round_stone(1.0),
        Some(100.0)
    ));
    assert_eq!(layout.stones.len(), 2);
}

#[test]
fn every_tail_stone_of_every_result_is_marked_locked() {
    let mut with_lock = two_piece_layout();
    append_locked(
        &mut with_lock,
        &[round_stone(0.5), round_stone(0.7)],
        Some(100.0),
    );
    let locks = locks_of(&[two_piece_layout(), with_lock], &[]);
    assert_eq!(locks.keys().copied().collect::<Vec<_>>(), [(1, 2), (1, 3)]);
    assert!(locks.values().all(|choice| choice.locked));
    assert!(locks_of(&[two_piece_layout()], &[]).is_empty());
}

/// The locked stones and Reasons of a result are the ones a fresh list gives back to its
/// locked tail stones; an unlocked choice is no lock.
#[test]
fn the_locked_stones_and_their_reasons_travel_from_a_result_to_a_fresh_list() {
    let mut choices = PlanSettingsOverrides::default();
    let before = sawn_layout(&[]);
    choices.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 2,
            locked: true,
            reason: "for the window".into(),
            ..StoneChoice::default()
        },
    );
    let kept = locked_stones(&before, 0, &choices);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].entry_id, before.stones[0].entry_id);
    assert_eq!(
        kept[0].pose,
        choices
            .stone_choice(0, 0)
            .expect("the choice is held")
            .pose_for(&before.stones[0].pose)
    );
    assert_ne!(
        kept[0].pose, before.stones[0].pose,
        "the chosen pose travels"
    );
    assert!(
        locked_stones(&before, 1, &choices).is_empty(),
        "the lock belongs to result 0"
    );
    let reasons = locked_reasons(&before, 0, &choices);
    assert_eq!(reasons, ["for the window"]);

    let fresh = vec![sawn_layout(&[kept[0]]), sawn_layout(&[kept[0]])];
    let locks = locks_of(&fresh, &reasons);
    assert_eq!(locks.keys().copied().collect::<Vec<_>>(), [(0, 1), (1, 1)]);
    for key in [(0_u32, 1_u32), (1_u32, 1_u32)] {
        let choice = &locks[&key];
        assert!(choice.locked);
        assert_eq!(choice.reason, "for the window");
        assert_eq!(
            choice.pose, 0,
            "the tail stone starts in the planner's pose"
        );
    }
    assert!(locks_of(&[sawn_layout(&[])], &reasons).is_empty());

    let mut open = PlanSettingsOverrides::default();
    open.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 1,
            ..StoneChoice::default()
        },
    );
    assert_eq!(locked_stones(&before, 0, &open), [] as [PlacedStone; 0]);
    assert_eq!(locked_reasons(&before, 0, &open), [] as [String; 0]);
}
