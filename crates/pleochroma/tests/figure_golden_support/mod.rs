//! The writer of the figure golden: the six stones, their readings and the file. Native only:
//! it reads three of the project's own designs from `designs/`.

use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use pleochroma::{
    color::metrics::{AxisProfile, FACE_GRID, TILT_ANGLES_DEG, evaluate_all_axes_profiles_geom},
    geometry::{GpuFacetPlane, StandardGemCuts, stone_metrics::measure_solid, tool::StoneGeometry},
    optics::materials::GemMaterial,
};
use pleochroma_figure_golden::{
    driver::{RUN_TARGET, parse},
    measure::{material_of, measure, planes_of},
    schema::{
        AZIMUTHS_DEG, Design, FORMAT, Golden, Inputs, MODEL, Material, Reading, require_cases,
        validate,
    },
    stones::{PLATE, ROOF},
};
use pleochroma_formats::asc::parse_asc;

/// The record, `tests/data/figure_golden.json` under the crate root.
pub fn golden_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join("figure_golden.json")
}

/// The planes of a table of outward normals and distances.
fn table_planes(table: &[([f32; 3], f32)]) -> Vec<[f32; 4]> {
    table
        .iter()
        .map(|&([x, y, z], distance)| [x, y, z, -distance])
        .collect()
}

/// The planes as the record holds them.
fn rows(planes: &[GpuFacetPlane]) -> Vec<[f32; 4]> {
    planes
        .iter()
        .map(|p| [p.normal[0], p.normal[1], p.normal[2], p.d])
        .collect()
}

/// The planes of the design file at `path`, relative to `designs/` at the workspace root.
fn design_planes(path: &str) -> Vec<[f32; 4]> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../designs")
        .join(path);
    let text = fs::read_to_string(&file)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
    let schedule = parse_asc(&text).expect("the design parses");
    rows(&StandardGemCuts::from_asc_schedule(&schedule))
}

/// A built-in material with its own optic axis.
fn built_in(name: &str) -> Material {
    let gem = GemMaterial::by_name(name).unwrap_or_else(|| panic!("no material {name}"));
    assert_eq!(gem.name, name, "the name picks another material");
    Material {
        name: name.to_owned(),
        index: None,
        c_axis: gem.c_axis.to_array(),
    }
}

/// The colorless material of the exact stones, index 1.54.
fn colorless() -> Material {
    Material {
        name: "analytic".to_owned(),
        index: Some(1.54),
        c_axis: GemMaterial::new_custom("analytic", 1.54, 0.0, 0.0, [0.0; 3])
            .c_axis
            .to_array(),
    }
}

/// The six stones of the record.
fn cases() -> Vec<Inputs> {
    let case = |id: &str, source: &str, material, birefringent, planes| Inputs {
        id: id.to_owned(),
        source: source.to_owned(),
        material,
        birefringent,
        planes,
    };
    vec![
        case(
            "plate",
            "the exact Plate of the ledger tests: a horizontal slab; its figures have closed forms",
            colorless(),
            false,
            table_planes(&PLATE),
        ),
        case(
            "roof",
            "the exact Roof of the ledger tests: two pavilion planes at 45 degrees; its \
             figures have closed forms",
            colorless(),
            false,
            table_planes(&ROOF),
        ),
        case(
            "pentalume_sapphire",
            "designs/Pentalume_Sapphire: the project's own design, a clipped pentagon with \
             five-fold symmetry, index about 1.76, uniaxial",
            built_in("Sapphire"),
            true,
            design_planes("Pentalume_Sapphire/Pentalume_Sapphire.asc"),
        ),
        case(
            "peridot_trefoil",
            "designs/Peridot_Trefoil_Design_Package: the project's own design, a trefoil with \
             three-fold symmetry, index about 1.65, biaxial",
            built_in("Peridot"),
            true,
            design_planes("Peridot_Trefoil_Design_Package/Peridot_Trefoil/Peridot_Trefoil.asc"),
        ),
        case(
            "emerald_estuary",
            "designs/Emerald_Estuary: the project's own design, an elongated emerald cut with \
             two-fold symmetry and 21 facets, index about 1.58, uniaxial",
            built_in("Emerald"),
            true,
            design_planes("Emerald_Estuary/Emerald_Estuary.asc"),
        ),
        case(
            "round_brilliant_zircon",
            "the library's standard round brilliant in Zircon, a strongly birefringent stone: \
             the pin of Doubling",
            built_in("Zircon"),
            true,
            rows(&StandardGemCuts::standard_round_brilliant()),
        ),
    ]
}

/// Requires that the planes of `inputs` bound a closed solid.
fn assert_closed(inputs: &Inputs) {
    let planes: Vec<_> = planes_of(inputs)
        .iter()
        .map(|p| {
            let [x, y, z] = p.normal;
            (
                glam::DVec3::new(f64::from(x), f64::from(y), f64::from(z)),
                -f64::from(p.d),
            )
        })
        .collect();
    assert!(
        measure_solid(&planes).is_some(),
        "{}: the planes bound no closed solid",
        inputs.id
    );
}

/// Requires that the tilt points of `reading` are those of the program's tilt sweep of the same
/// stone, and the table-up figures its table-up entry.
fn assert_sweep_agrees(inputs: &Inputs, reading: &Reading) {
    let planes = planes_of(inputs);
    let material = material_of(&inputs.material).expect("a material");
    let axes: Vec<AxisProfile> =
        evaluate_all_axes_profiles_geom(StoneGeometry::planes_only(&planes), &material);
    assert_eq!(axes.len(), AZIMUTHS_DEG.len());
    for point in &reading.tilt {
        let azimuth_index = AZIMUTHS_DEG
            .iter()
            .position(|&a| a == point.azimuth_deg)
            .expect("an axis of the sweep");
        let at = TILT_ANGLES_DEG
            .iter()
            .position(|&t| t == point.tilt_deg)
            .expect("a tilt of the sweep");
        let profile = &axes[azimuth_index];
        for (name, swept, listed) in [
            ("brilliance", profile.brilliance[at], point.brilliance_pct),
            ("windowing", profile.windowing[at], point.windowing_pct),
            ("extinction", profile.extinction[at], point.extinction_pct),
        ] {
            assert!(
                (swept - listed).abs() <= 1e-4,
                "{} {}/{} {name}: sweep {swept}, pose {listed}",
                inputs.id,
                point.azimuth_deg,
                point.tilt_deg
            );
        }
    }
}

/// The record measured by this build.
fn record() -> Golden {
    let designs = cases()
        .into_iter()
        .map(|inputs| {
            assert_closed(&inputs);
            let reading = measure(&inputs).unwrap_or_else(|error| panic!("{error}"));
            assert_sweep_agrees(&inputs, &reading);
            Design { inputs, reading }
        })
        .collect();
    Golden {
        format: FORMAT,
        model: MODEL,
        target: RUN_TARGET.to_owned(),
        grid: FACE_GRID,
        designs,
    }
}

/// The file's text: the header and then one stone a line.
fn text_of(golden: &Golden) -> String {
    let target = serde_json::to_string(&golden.target).expect("a string serializes");
    let designs: Vec<String> = golden
        .designs
        .iter()
        .map(|design| serde_json::to_string(design).expect("a stone serializes"))
        .collect();
    format!(
        "{{\"format\":{},\"model\":{},\"target\":{target},\"grid\":{},\"designs\":[\n{}\n]}}\n",
        golden.format,
        golden.model,
        golden.grid,
        designs.join(",\n")
    )
}

/// The values of `golden`, for the review before the file is accepted.
fn review(golden: &Golden) -> String {
    let mut out = String::new();
    for design in &golden.designs {
        let reading = &design.reading;
        // Writing to a String cannot fail.
        let _ = writeln!(out, "{}: M {}", design.inputs.id, reading.on_stone);
        for figure in &reading.figures {
            let _ = writeln!(out, "  {} = {} {}", figure.name, figure.value, figure.unit);
        }
        let _ = writeln!(
            out,
            "  zones red, green, blue, leak, lost = {:?}",
            reading.zone_shares
        );
        for point in &reading.tilt {
            let _ = writeln!(
                out,
                "  tilt {}/{}: M {}, brilliance {}, windowing {}, extinction {}",
                point.azimuth_deg,
                point.tilt_deg,
                point.on_stone,
                point.brilliance_pct,
                point.windowing_pct,
                point.extinction_pct
            );
        }
    }
    out
}

/// Writes the record to `target` when `opt_in` is `1`, and says whether it did. The written
/// text is read back and must give the same record, planes bit for bit.
pub fn write_golden_if_enabled(opt_in: Option<&str>, target: &Path) -> bool {
    if opt_in != Some("1") {
        eprintln!(
            "write_figure_golden: not opted in, nothing written; set \
             PLEOCHROMA_WRITE_FIGURE_GOLDEN=1"
        );
        return false;
    }
    let golden = record();
    let mut problems = validate("golden", &golden);
    problems.extend(require_cases(&golden));
    assert!(problems.is_empty(), "{problems:#?}");
    let text = text_of(&golden);
    let read = parse(&text).unwrap_or_else(|error| panic!("{error}"));
    assert!(read == golden, "the text does not read back as the record");
    for (read, built) in read.designs.iter().zip(&golden.designs) {
        let bits = |planes: &[[f32; 4]]| -> Vec<u32> {
            planes.iter().flatten().map(|v| v.to_bits()).collect()
        };
        assert_eq!(bits(&read.inputs.planes), bits(&built.inputs.planes));
    }
    let folder = target.parent().expect("the record's path has a folder");
    fs::create_dir_all(folder).expect("the data folder can be created");
    fs::write(target, text).expect("the record can be written");
    println!("{}", review(&golden));
    println!("wrote {}", target.display());
    true
}
