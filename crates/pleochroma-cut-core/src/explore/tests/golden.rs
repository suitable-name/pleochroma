//! Golden fixtures of the search: six runs on five designs, and the text a run is pinned by.
//!
//! The fixtures are the published Pentalume Sapphire (a copy of its `.psdd` in `fixtures/`), the
//! standard round brilliant, the built-in Emerald Step Cut in two materials (the step-cut template
//! is the only step cut the crate builds in), and an earlier Pentalume whose tiers float. Each run
//! is Quick sized at the default rating range, with one fixed seed, `ExploreOptions::default()` and
//! the local scorer. The sixth fixture runs the Pentalume whose tiers float again, with Quick taken
//! to three steps (`carry` [3, 2]): the multi-step run. It is the one fixture whose Quick run finds
//! a path, so its step 1 has a design to carry; on the published Pentalume no design of step 1 is
//! carried, and its run of three steps is its run of one.
//!
//! The text form of a result holds one line per fact: the model versions, the range, the weaknesses
//! with their severities, and per path its family, parameters, addressed weakness, utility, the
//! gate's facts, its costs, the tiers of its design and every figure. A path of more than one step
//! adds one line per step (family, ordinal, tier codes, utility), and a family's tried line names
//! the children that were the same as an earlier stone only when there were any, so a run of one
//! step prints what it always printed. Floats are printed with three
//! decimals: the figures are `f32` with a last bit near 1e-5 at 100, so three decimals ignore the
//! last bit and still show a change of a thousandth of a point. A figure that sits exactly on a
//! rounding edge can still flip; if it does, the re-pin below settles it. The hash of the planes is
//! left out for the same reason (it is exact to the bit), and so are the tilt profile entries (the
//! rated means summarize them).
//!
//! The golden files do not exist until the owner writes them: run
//! `PLEOCHROMA_WRITE_EXPLORE_GOLDENS=1 cargo test -p pleochroma-cut-core --lib -- --ignored
//! write_explore_goldens` once, read the files and keep them. The tests `golden_*` read them.

use super::{brilliant, diamond};
use crate::{
    design::{CutMeet, Design},
    explore::{
        EXPLORE_MODEL_VERSION, ExploreConfig, ExploreHooks, ExploreOptions, ExploreResult, Gated,
        MoveParams, PathFigures, ScoredOn, Weakness, explore_design_with,
    },
    native::design_from_str,
    preform::PreformSpec,
    templates::TEMPLATES,
};
use pleochroma::{
    color::metrics::{PATTERN_MODEL_VERSION, RegionFigures},
    optics::materials::GemMaterial,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The command that writes the golden files.
const WRITER_COMMAND: &str = "PLEOCHROMA_WRITE_EXPLORE_GOLDENS=1 cargo test -p pleochroma-cut-core --lib -- --ignored write_explore_goldens";

/// The run seed of every golden run.
const GOLDEN_SEED: u64 = 20_261_202;

/// The published Pentalume Sapphire, copied byte for byte from the info site's download.
const PENTALUME_PSDD: &str = include_str!("fixtures/Pentalume_Sapphire.psdd");

/// An earlier Pentalume Sapphire design, whose depths an optimizer set freely, so a cutter finds
/// some of its tiers float. The same text the cut-meets tests hold (they keep it private).
const PENTALUME_FREED: &str = "\
GemCad 5.0
g 80 0
y 5 y
I 1.7680773735046387
H Pentalume Sapphire
H Designed by Niklas Gussek
a -43 0.7130808923813132 0 n P1_Five_broad_mains 16 32 48 64
a -40.5 0.7661935481511087 8 n P2_Five_corner_guards 24 40 56 72
a -44 0.7955073176906 76 n P3_Ten_shoulder_splits 4 12 20 28 36 44 52 60 68
a 90 1 0 n G1_Five_long_sides 16 32 48 64 G Set stone size.
a 90 1.13 8 n G2_Five_clipping_flats 24 40 56 72
a 34 0.5944270003043362 0 n C1_Five_broad_bezels 16 32 48 64
a 30 0.6018060796608384 8 n C2_Five_corner_bezels 24 40 56 72
a 33 0.6346315320439263 76 n C3_Ten_shoulder_facets 4 12 20 28 36 44 52 60 68
a 0 0.35 n Table
";

/// The six golden runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fixture {
    /// The published Pentalume Sapphire: every tier meets a point, the girdle is level.
    Pentalume,
    /// The standard round brilliant in diamond.
    RoundBrilliant,
    /// The Emerald Step Cut template in emerald, the material it is cut for.
    StepEmerald,
    /// The same step cut in sapphire, an index it is not cut for.
    StepSapphire,
    /// An earlier Pentalume in sapphire with tiers that float.
    FloatingTier,
    /// The Pentalume whose tiers float again, with a run of three steps.
    FloatingTierSteps,
}

impl Fixture {
    /// Every fixture, in the order of the golden files.
    const ALL: [Self; 6] = [
        Self::Pentalume,
        Self::RoundBrilliant,
        Self::StepEmerald,
        Self::StepSapphire,
        Self::FloatingTier,
        Self::FloatingTierSteps,
    ];

    /// The name the golden file and its first line carry.
    const fn name(self) -> &'static str {
        match self {
            Self::Pentalume => "pentalume",
            Self::RoundBrilliant => "round_brilliant",
            Self::StepEmerald => "step_cut_emerald",
            Self::StepSapphire => "step_cut_sapphire",
            Self::FloatingTier => "floating_tier",
            Self::FloatingTierSteps => "floating_tier_steps",
        }
    }

    /// The request of the fixture's run.
    const fn config(self) -> ExploreConfig {
        match self {
            Self::FloatingTierSteps => steps_config(),
            Self::Pentalume
            | Self::RoundBrilliant
            | Self::StepEmerald
            | Self::StepSapphire
            | Self::FloatingTier => golden_config(),
        }
    }

    /// The file name of the golden text.
    fn golden_file(self) -> String {
        format!("{}.golden.txt", self.name())
    }

    /// The slot of the shared first run.
    const fn slot(self) -> usize {
        self as usize
    }

    /// The design of the fixture, loaded or built.
    fn design(self) -> Design {
        match self {
            Self::Pentalume => {
                design_from_str(PENTALUME_PSDD)
                    .expect("the published Pentalume file loads")
                    .design
            }
            Self::RoundBrilliant => brilliant(),
            Self::StepEmerald | Self::StepSapphire => template_design("Emerald Step Cut"),
            Self::FloatingTier | Self::FloatingTierSteps => floating_pentalume(),
        }
    }

    /// The material the fixture is rated in.
    fn material(self) -> GemMaterial {
        match self {
            Self::Pentalume | Self::StepSapphire | Self::FloatingTier | Self::FloatingTierSteps => {
                GemMaterial::by_name("Sapphire").expect("sapphire is built in")
            }
            Self::RoundBrilliant => diamond(),
            Self::StepEmerald => GemMaterial::by_name("Emerald").expect("emerald is built in"),
        }
    }
}

/// The built-in template called `name` on its own rough, as the New Design dialog creates it.
fn template_design(name: &str) -> Design {
    let spec = TEMPLATES
        .iter()
        .find(|spec| spec.name == name)
        .unwrap_or_else(|| panic!("no template {name:?}"));
    Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers())
}

/// The earlier Pentalume whose tiers float, read as the app opens a bare `.asc` file. Its Quick run
/// finds a path, so a run of several steps on it carries a design into step 2; the tests of the
/// multi-step search run on it for that reason.
pub(super) fn floating_pentalume() -> Design {
    design_from_asc(PENTALUME_FREED)
}

/// A design read from `.asc` text the way the app opens a bare `.asc` file: every tier pinned to
/// its recorded depth.
fn design_from_asc(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("the fixture parses");
    let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
    Design::from_asc_schedule(preform, &schedule)
}

/// The Quick request of every golden run: the default rating range and one seed.
const fn golden_config() -> ExploreConfig {
    ExploreConfig::quick(GOLDEN_SEED)
}

/// The request of the multi-step fixture: Quick taken to three steps, carrying 3 then 2 designs.
const fn steps_config() -> ExploreConfig {
    let mut config = golden_config();
    config.budget = config.budget.with_steps(3);
    config.budget.carry = [3, 2, 0, 0];
    config
}

/// A fresh run on `fixture`, under the local scorer.
fn run(fixture: Fixture) -> ExploreResult {
    explore_design_with(
        &fixture.design(),
        &fixture.material(),
        &fixture.config(),
        &ExploreOptions::default(),
        &[],
        &ExploreHooks::none(),
    )
}

/// The first run on `fixture`, shared by the tests of this file.
fn first_run(fixture: Fixture) -> &'static ExploreResult {
    static RUNS: [OnceLock<ExploreResult>; 6] = [const { OnceLock::new() }; 6];
    RUNS[fixture.slot()].get_or_init(|| run(fixture))
}

// ---------------------------------------------------------------------------------------------
// The text form
// ---------------------------------------------------------------------------------------------

/// A float with three decimals; a negative zero prints as a plain zero.
fn num(value: f64) -> String {
    let text = format!("{value:.3}");
    if text == "-0.000" {
        "0.000".to_owned()
    } else {
        text
    }
}

/// An `f32` figure with three decimals.
fn num32(value: f32) -> String {
    num(f64::from(value))
}

/// An optional float with three decimals, or `none`.
fn opt(value: Option<f64>) -> String {
    value.map_or_else(|| "none".to_owned(), num)
}

/// An optional `f32` with three decimals, or `none`.
fn opt32(value: Option<f32>) -> String {
    opt(value.map(f64::from))
}

/// A list of floats, comma separated.
fn list(values: &[f64]) -> String {
    values
        .iter()
        .map(|&value| num(value))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The lines of a golden file, one fact each.
#[derive(Default)]
struct Golden {
    /// The text so far.
    text: String,
}

impl Golden {
    /// Adds the line `key: value`.
    fn fact(&mut self, key: &str, value: &str) {
        self.text.push_str(key);
        self.text.push_str(": ");
        self.text.push_str(value);
        self.text.push('\n');
    }
}

/// The figures of one pattern region on one line.
fn region_text(region: &RegionFigures) -> String {
    format!(
        "lit={} observer={} dark={} zone=[{}, {}, {}] evenness={} static={} flip={} grain={} \
         edge={} spread_deg={} virtual_facets={} overhead_contrast={}",
        num32(region.lit_pct),
        num32(region.observer_pct),
        num32(region.dark_pct),
        num32(region.zone_pct[0]),
        num32(region.zone_pct[1]),
        num32(region.zone_pct[2]),
        num32(region.zone_evenness),
        num32(region.static_pct),
        num32(region.flip_pct),
        num32(region.grain_pct),
        num32(region.edge_pct),
        num32(region.direction_spread_deg),
        region.virtual_facets,
        num32(region.overhead_contrast),
    )
}

/// The table-up facts of `figures`, under `prefix`.
fn table_up_facts(out: &mut Golden, prefix: &str, figures: &PathFigures) {
    let table = &figures.table_up;
    let rows = [
        ("brilliance_pct", table.brilliance_pct),
        ("fire_index", table.fire_index),
        ("scintillation_pct", table.scintillation_pct),
        ("windowing_pct", table.windowing_pct),
        ("extinction_pct", table.extinction_pct),
        ("doubling_arcmin", table.doubling_arcmin),
    ];
    for (name, value) in rows {
        out.fact(&format!("{prefix}table_up.{name}"), &num32(value));
    }
    out.fact(
        &format!("{prefix}table_up.contrast"),
        &opt32(table.contrast()),
    );
    out.fact(
        &format!("{prefix}table_up.fire_and_scintillation_measured"),
        &table.fire_and_scintillation_measured.to_string(),
    );
}

/// The pattern facts of both grids, the dark pocket and the tilt facts, under `prefix`.
fn pattern_facts(out: &mut Golden, prefix: &str, figures: &PathFigures) {
    let grids = [
        ("pattern", &figures.pattern),
        ("pattern_second_grid", &figures.pattern_second_grid),
    ];
    for (grid, pattern) in grids {
        let regions = [
            ("center", &pattern.center),
            ("mid", &pattern.mid),
            ("rim", &pattern.rim),
            ("face", &pattern.face),
        ];
        for (region, region_figures) in regions {
            out.fact(
                &format!("{prefix}{grid}.{region}"),
                &region_text(region_figures),
            );
        }
    }
    out.fact(
        &format!("{prefix}dark_pocket_pct"),
        &num32(figures.dark_pocket_pct),
    );
    let small = figures.small_tilt_windowing_pct.map_or_else(
        || "none".to_owned(),
        |values| {
            values
                .iter()
                .map(|&value| num32(value))
                .collect::<Vec<_>>()
                .join(", ")
        },
    );
    out.fact(
        &format!("{prefix}small_tilt_windowing_pct"),
        &format!("[{small}]"),
    );
    out.fact(
        &format!("{prefix}tilt_means"),
        &format!(
            "brilliance={} windowing={} extinction={}",
            num32(figures.tilt_means.brilliance),
            num32(figures.tilt_means.windowing),
            num32(figures.tilt_means.extinction),
        ),
    );
    out.fact(
        &format!("{prefix}tilt_rating_range_deg"),
        &figures.tilt_rating_range_deg.to_string(),
    );
}

/// The shape and cutting facts of `figures`, under `prefix`.
fn shape_facts(out: &mut Golden, prefix: &str, figures: &PathFigures) {
    let shape = &figures.shape;
    let rows = [
        ("volumetric_yield", opt(shape.volumetric_yield)),
        ("carat_weight", opt(shape.carat_weight)),
        ("depth_pct", opt(shape.depth_pct)),
        ("table_width_pct", opt(shape.table_width_pct)),
        ("crown_height_pct", opt(shape.crown_height_pct)),
        ("pavilion_depth_pct", opt(shape.pavilion_depth_pct)),
        (
            "girdle_thickness_pct",
            shape.girdle_thickness_pct.map_or_else(
                || "none".to_owned(),
                |(thin, thick)| format!("{} to {}", num(thin), num(thick)),
            ),
        ),
        ("facet_count", shape.facet_count.to_string()),
        ("tier_count", shape.tier_count.to_string()),
        ("smallest_facet_area_w2", opt(shape.smallest_facet_area_w2)),
        ("smallest_facet_mm", opt(shape.smallest_facet_mm)),
    ];
    for (name, value) in rows {
        out.fact(&format!("{prefix}shape.{name}"), &value);
    }
}

/// Every figure of `figures`, under `prefix`.
fn figure_facts(out: &mut Golden, prefix: &str, figures: &PathFigures) {
    table_up_facts(out, prefix, figures);
    pattern_facts(out, prefix, figures);
    shape_facts(out, prefix, figures);
}

/// The weaknesses of the base, most severe first.
fn weakness_facts(out: &mut Golden, weaknesses: &[Weakness]) {
    for (place, weakness) in weaknesses.iter().enumerate() {
        out.fact(
            &format!("weakness.{place}"),
            &format!(
                "{:?} region={:?} severity={}",
                weakness.kind,
                weakness.region,
                num32(weakness.severity)
            ),
        );
        for (value, amount) in &weakness.values {
            out.fact(&format!("weakness.{place}.{value:?}"), &num32(*amount));
        }
    }
}

/// The parameters of a move on one line.
fn params_text(params: &MoveParams) -> String {
    let extra = params
        .extra
        .iter()
        .map(|(name, value)| format!("{name}={}", num(*value)))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "family={:?} ordinal={} tiers={:?} codes={:?} index_set=[{}] angle_deg={} \
         angle_offset_deg={} amount={} teeth={:?} corner_tiers={:?} count_change={:?} \
         extra=[{extra}]",
        params.family,
        params.ordinal,
        params.tiers,
        params.tier_codes,
        list(&params.index_set),
        opt(params.angle_deg),
        opt(params.angle_offset_deg),
        opt(params.amount),
        params.teeth,
        params.corner_tiers,
        params.count_change,
    )
}

/// What a tier's meet says, on one line.
fn meet_text(meet: &CutMeet) -> String {
    match meet {
        CutMeet::Anchor(anchor) => format!("anchor {anchor:?}"),
        CutMeet::Meets(tiers) => format!("meets {tiers:?}"),
        CutMeet::Floats { miss, nearest } => {
            format!("floats nearest={nearest:?} miss={}", num(*miss))
        }
    }
}

/// The gate's facts about a path, under `prefix`.
fn gate_facts(out: &mut Golden, prefix: &str, gated: &Gated) {
    for (tier, meet) in gated.meets.tiers.iter().enumerate() {
        out.fact(&format!("{prefix}gate.meet.{tier}"), &meet_text(meet));
    }
    out.fact(&format!("{prefix}gate.size"), &num(gated.meets.size));
    out.fact(
        &format!("{prefix}gate.floating"),
        &format!("{:?}", gated.floating),
    );
    out.fact(
        &format!("{prefix}gate.girdle"),
        &format!("{:?}", gated.girdle),
    );
    out.fact(
        &format!("{prefix}gate.table_set_by_size"),
        &gated.table_set_by_size.to_string(),
    );
    out.fact(
        &format!("{prefix}gate.outline_changed"),
        &gated.outline_changed.to_string(),
    );
    for (place, snap) in gated.snapped.iter().enumerate() {
        out.fact(
            &format!("{prefix}gate.snapped.{place}"),
            &format!(
                "tier={} old_mast={} new_mast={} meets={:?}",
                snap.tier,
                num(snap.old_mast),
                num(snap.new_mast),
                snap.meets
            ),
        );
    }
}

/// The facts of path number `place`.
fn path_facts(out: &mut Golden, place: usize, path: &crate::explore::Path) {
    let prefix = format!("path.{place}.");
    out.fact(
        &format!("{prefix}head"),
        &format!(
            "id={} parent={:?} family={:?} addresses={:?} utility={}",
            path.id.0,
            path.parent.map(|parent| parent.0),
            path.family,
            path.addresses,
            num32(path.utility)
        ),
    );
    out.fact(&format!("{prefix}params"), &params_text(&path.params));
    for (step, params) in path.chain.iter().enumerate() {
        out.fact(&format!("{prefix}chain.{step}"), &params_text(params));
    }
    if path.steps.len() > 1 {
        for (step, held) in path.steps.iter().enumerate() {
            out.fact(
                &format!("{prefix}step.{step}"),
                &format!(
                    "family={:?} ordinal={} codes={:?} utility={} full_figures={}",
                    held.family,
                    held.params.ordinal,
                    held.params.tier_codes,
                    num32(held.utility),
                    held.full_figures
                ),
            );
        }
    }
    gate_facts(out, &prefix, &path.gated);
    for (step, cost) in path.costs.iter().enumerate() {
        out.fact(
            &format!("{prefix}cost.{step}"),
            &format!(
                "{:?} worsening={} cost={}",
                cost.figure,
                num32(cost.worsening),
                num32(cost.cost)
            ),
        );
    }
    for (tier, design_tier) in path.design.tiers.iter().enumerate() {
        out.fact(
            &format!("{prefix}design.tier.{tier}"),
            &format!(
                "{} angle_deg={} indices=[{}]",
                design_tier.name,
                num(design_tier.angle_deg),
                list(&design_tier.indices)
            ),
        );
    }
    figure_facts(out, &format!("{prefix}figure."), &path.figures);
}

/// What was tried, family by family.
fn tried_facts(out: &mut Golden, result: &ExploreResult) {
    for tried in &result.tried.families {
        let failures = tried
            .gate_failures
            .iter()
            .map(|(kind, count)| format!("{kind:?}={count}"))
            .collect::<Vec<_>>()
            .join(", ");
        let same = if tried.same_as_earlier > 0 {
            format!(" same_as_earlier={}", tried.same_as_earlier)
        } else {
            String::new()
        };
        out.fact(
            &format!("tried.{:?}", tried.family),
            &format!(
                "not_tried={:?} seeds={} gate_failures=[{failures}] too_sensitive={} worse={} \
                 shown={}{same}",
                tried.not_tried, tried.seeds, tried.too_sensitive, tried.worse, tried.shown
            ),
        );
    }
}

/// Where the final scoring ran, in words.
fn place_text(place: &ScoredOn) -> String {
    match place {
        ScoredOn::ThisComputer => "this computer".to_owned(),
        ScoredOn::Worker(name) => format!("worker {name}"),
    }
}

/// The golden text of `result`, the run on `fixture`.
fn golden_text(fixture: Fixture, result: &ExploreResult) -> String {
    let mut out = Golden::default();
    out.fact("golden", "Design Paths; floats have three decimals");
    out.fact("fixture", fixture.name());
    out.fact("explore_model_version", &result.model_version.to_string());
    out.fact("pattern_model_version", &PATTERN_MODEL_VERSION.to_string());
    out.fact(
        "tilt_rating_range_deg",
        &result.tilt_rating_range_deg.to_string(),
    );
    out.fact("scored_on", &place_text(&result.scored_on));
    out.fact("stopped_early", &result.stopped_early.to_string());
    out.fact("base.tier_count", &result.base.tier_count.to_string());
    out.fact("base.facet_count", &result.base.facet_count.to_string());
    out.fact("base.girdle", &format!("{:?}", result.base.girdle));
    out.fact("base.floating", &format!("{:?}", result.base.floating));
    figure_facts(&mut out, "base.figure.", &result.base.figures);
    weakness_facts(&mut out, &result.weaknesses);
    out.fact("path_count", &result.paths.len().to_string());
    for (place, path) in result.paths.iter().enumerate() {
        path_facts(&mut out, place, path);
    }
    tried_facts(&mut out, result);
    out.text
}

// ---------------------------------------------------------------------------------------------
// The files
// ---------------------------------------------------------------------------------------------

/// The folder of the fixtures and the golden files.
fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("explore")
        .join("tests")
        .join("fixtures")
}

/// The first line where `expected` and `actual` differ, in words.
fn first_difference(expected: &str, actual: &str) -> String {
    for (number, (stored, fresh)) in expected.lines().zip(actual.lines()).enumerate() {
        if stored != fresh {
            return format!(
                "line {} differs:\n  golden: {stored}\n  fresh:  {fresh}",
                number + 1
            );
        }
    }
    format!(
        "the golden has {} lines and the fresh run {}",
        expected.lines().count(),
        actual.lines().count()
    )
}

/// Compares a fresh text of `fixture` with its golden file.
fn check_golden(fixture: Fixture) {
    let path = fixtures_dir().join(fixture.golden_file());
    let Ok(stored) = fs::read_to_string(&path) else {
        panic!(
            "The golden file {} does not exist yet: run `{WRITER_COMMAND}` once, read the files \
             it writes and keep them.",
            fixture.golden_file()
        );
    };
    let stored = stored.replace("\r\n", "\n");
    let fresh = golden_text(fixture, first_run(fixture));
    assert!(
        stored == fresh,
        "The run on {} no longer matches {}: {}. If the change is meant, write the files again \
         with `{WRITER_COMMAND}`.",
        fixture.name(),
        fixture.golden_file(),
        first_difference(&stored, &fresh)
    );
}

#[test]
#[ignore = "writes the golden files of explore/tests/fixtures; needs PLEOCHROMA_WRITE_EXPLORE_GOLDENS=1"]
fn write_explore_goldens() {
    assert!(
        std::env::var("PLEOCHROMA_WRITE_EXPLORE_GOLDENS").is_ok_and(|value| value == "1"),
        "writing the golden files is explicit: set PLEOCHROMA_WRITE_EXPLORE_GOLDENS=1"
    );
    let dir = fixtures_dir();
    fs::create_dir_all(&dir).expect("the fixtures folder can be made");
    for fixture in Fixture::ALL {
        let text = golden_text(fixture, &run(fixture));
        fs::write(dir.join(fixture.golden_file()), text).expect("the golden file can be written");
    }
}

#[test]
fn golden_pentalume() {
    check_golden(Fixture::Pentalume);
}

#[test]
fn golden_round_brilliant() {
    check_golden(Fixture::RoundBrilliant);
}

#[test]
fn golden_step_cut_emerald() {
    check_golden(Fixture::StepEmerald);
}

#[test]
fn golden_step_cut_sapphire() {
    check_golden(Fixture::StepSapphire);
}

#[test]
fn golden_floating_tier() {
    check_golden(Fixture::FloatingTier);
}

#[test]
fn golden_floating_tier_steps() {
    check_golden(Fixture::FloatingTierSteps);
}

#[test]
fn a_run_is_the_same_twice_on_every_fixture() {
    for fixture in Fixture::ALL {
        let first = first_run(fixture);
        let second = run(fixture);
        assert_eq!(
            golden_text(fixture, first),
            golden_text(fixture, &second),
            "{}",
            fixture.name()
        );
        assert_eq!(first, &second, "{}", fixture.name());
    }
}

#[test]
fn every_golden_run_reaches_its_end_on_this_computer() {
    for fixture in Fixture::ALL {
        let result = first_run(fixture);
        assert!(!result.stopped_early, "{}", fixture.name());
        assert_eq!(
            result.model_version,
            EXPLORE_MODEL_VERSION,
            "{}",
            fixture.name()
        );
        assert_eq!(result.tilt_rating_range_deg, 30, "{}", fixture.name());
        assert_eq!(
            result.scored_on,
            ScoredOn::ThisComputer,
            "{}",
            fixture.name()
        );
        assert_eq!(result.tried.families.len(), 12, "{}", fixture.name());
    }
}

#[test]
fn the_fixtures_are_what_their_names_say() {
    assert_eq!(
        first_run(Fixture::Pentalume).base.floating,
        [] as [usize; 0]
    );
    assert_ne!(
        first_run(Fixture::FloatingTier).base.floating,
        [] as [usize; 0]
    );
    assert_eq!(
        first_run(Fixture::StepEmerald).base.tier_count,
        Fixture::StepEmerald.design().tiers.len()
    );
    let steps = first_run(Fixture::FloatingTierSteps);
    let one_step = first_run(Fixture::FloatingTier);
    assert_eq!(steps.base, one_step.base, "one design, one base");
    assert!(
        !one_step.paths.is_empty(),
        "the Quick run finds a path, so step 1 has a design to carry"
    );
    assert!(
        steps.tried.designs_tried() > one_step.tried.designs_tried(),
        "the run of three steps reaches step 2: it tries the children of a carried design too \
         ({} designs against {})",
        steps.tried.designs_tried(),
        one_step.tried.designs_tried()
    );
    assert!(
        steps
            .paths
            .iter()
            .all(|path| (1..=3).contains(&path.steps.len())),
        "at most three steps"
    );
}
