//! The numbers of `[source]`, `[render_effects]` and `[crystal_axis_plan]`: a value that is not
//! finite is refused on read and on write, with the name of its field.

use super::{tests::sample, *};
use crate::native::SourceTable;

type Setter = fn(&mut DesignFile, f64);

fn source(file: &mut DesignFile) -> &mut SourceTable {
    file.source.as_mut().expect("the base holds [source]")
}

fn effects(file: &mut DesignFile) -> &mut RenderEffectsTable {
    file.render_effects
        .as_mut()
        .expect("the base holds [render_effects]")
}

fn inclusions(file: &mut DesignFile) -> &mut InclusionEffectsTable {
    effects(file)
        .inclusions
        .as_mut()
        .expect("the base holds [render_effects.inclusions]")
}

fn structure(file: &mut DesignFile) -> &mut StructureEffectsTable {
    effects(file)
        .structure
        .as_mut()
        .expect("the base holds [render_effects.structure]")
}

fn plan(file: &mut DesignFile) -> &mut CrystalAxisPlanTable {
    file.crystal_axis_plan
        .as_mut()
        .expect("the base holds [crystal_axis_plan]")
}

/// A design that holds the three tables with every number present.
fn base() -> DesignFile {
    let mut file = sample();
    file.source = Some(SourceTable {
        vol_w3: Some(0.5),
        lw: Some(1.5),
        cw: Some(0.3),
        pw: Some(0.4),
        hw: Some(0.7),
        unknown: toml::Table::new(),
    });
    file.render_effects = Some(RenderEffectsTable {
        inclusion_sigma_s: 0.5,
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 10.5,
        c_axis_azimuth_deg: 20.5,
        c_axis_second_azimuth_deg: Some(30.5),
        girdle_frosted: false,
        edge_rounding_radius: 0.01,
        edge_abrasion_width: 0.02,
        edge_abrasion_alpha: 0.35,
        edge_abrasion_halo_rq_nm: 4.5,
        inclusions: Some(InclusionEffectsTable {
            preset: "Fine Silk".to_string(),
            density: 0.5,
            turn_deg: Some(30.5),
            sheen: None,
            color: None,
            unknown: toml::Table::new(),
        }),
        structure: Some(StructureEffectsTable {
            pattern: "Harlequin".to_string(),
            seed: 12_345,
            size: Some(0.25),
            color_low_nm: 440.5,
            color_high_nm: 680.5,
            purity: 0.05,
            coverage: 0.8,
            unknown: toml::Table::new(),
        }),
        unknown: toml::Table::new(),
    });
    file.crystal_axis_plan = Some(CrystalAxisPlanTable {
        rule: "custom_angle".to_string(),
        tilt_deg: Some(12.5),
        azimuth_deg: Some(45.5),
        preset: None,
        tolerance_deg: 5.5,
        strength: "preferred".to_string(),
        weight_per_deg: Some(2.5),
        source: "plan".to_string(),
        reason: String::new(),
        unknown: toml::Table::new(),
    });
    file
}

/// The 24 numbers of the three tables: the dotted field name and a setter.
fn rows() -> Vec<(&'static str, Setter)> {
    vec![
        ("source.vol_w3", |f, v| source(f).vol_w3 = Some(v)),
        ("source.lw", |f, v| source(f).lw = Some(v)),
        ("source.cw", |f, v| source(f).cw = Some(v)),
        ("source.pw", |f, v| source(f).pw = Some(v)),
        ("source.hw", |f, v| source(f).hw = Some(v)),
        ("render_effects.inclusion_sigma_s", |f, v| {
            effects(f).inclusion_sigma_s = v;
        }),
        ("render_effects.c_axis_tilt_deg", |f, v| {
            effects(f).c_axis_tilt_deg = v;
        }),
        ("render_effects.c_axis_azimuth_deg", |f, v| {
            effects(f).c_axis_azimuth_deg = v;
        }),
        ("render_effects.c_axis_second_azimuth_deg", |f, v| {
            effects(f).c_axis_second_azimuth_deg = Some(v);
        }),
        ("render_effects.edge_rounding_radius", |f, v| {
            effects(f).edge_rounding_radius = v;
        }),
        ("render_effects.edge_abrasion_width", |f, v| {
            effects(f).edge_abrasion_width = v;
        }),
        ("render_effects.edge_abrasion_alpha", |f, v| {
            effects(f).edge_abrasion_alpha = v;
        }),
        ("render_effects.edge_abrasion_halo_rq_nm", |f, v| {
            effects(f).edge_abrasion_halo_rq_nm = v;
        }),
        ("render_effects.inclusions.density", |f, v| {
            inclusions(f).density = v;
        }),
        ("render_effects.inclusions.turn_deg", |f, v| {
            inclusions(f).turn_deg = Some(v);
        }),
        ("render_effects.structure.size", |f, v| {
            structure(f).size = Some(v);
        }),
        ("render_effects.structure.color_low_nm", |f, v| {
            structure(f).color_low_nm = v;
        }),
        ("render_effects.structure.color_high_nm", |f, v| {
            structure(f).color_high_nm = v;
        }),
        ("render_effects.structure.purity", |f, v| {
            structure(f).purity = v;
        }),
        ("render_effects.structure.coverage", |f, v| {
            structure(f).coverage = v;
        }),
        ("crystal_axis_plan.tilt_deg", |f, v| {
            plan(f).tilt_deg = Some(v);
        }),
        ("crystal_axis_plan.azimuth_deg", |f, v| {
            plan(f).azimuth_deg = Some(v);
        }),
        ("crystal_axis_plan.tolerance_deg", |f, v| {
            plan(f).tolerance_deg = v;
        }),
        ("crystal_axis_plan.weight_per_deg", |f, v| {
            plan(f).weight_per_deg = Some(v);
        }),
    ]
}

/// The number of float-typed keys a table writes when every number is present.
fn float_keys<T: serde::Serialize>(table: &T) -> usize {
    let value = toml::Value::try_from(table).expect("the table serializes");
    value
        .as_table()
        .expect("a table")
        .values()
        .filter(|v| v.is_float())
        .count()
}

/// A number that is not finite is refused in `[source]`, `[render_effects]`
/// (and its two nested tables) and `[crystal_axis_plan]`, on read and on write, naming the
/// field; every float key of the tables has a row.
#[test]
fn a_number_that_is_not_finite_is_refused_in_source_render_effects_and_crystal_axis_plan() {
    let base = base();
    let raw = |file: &DesignFile| toml::to_string_pretty(file).expect("raw serialization");
    parse(&raw(&base)).expect("the base reads");
    to_string(&base).expect("the base writes");

    let rows = rows();
    assert_eq!(rows.len(), 24);
    let rows_with = |prefix: &str, dotted: bool| {
        rows.iter()
            .filter(|(name, _)| {
                name.strip_prefix(prefix)
                    .is_some_and(|rest| dotted == rest.contains('.'))
            })
            .count()
    };
    let effects_table = base.render_effects.as_ref().expect("set");
    assert_eq!(float_keys(&base.source), rows_with("source.", false));
    assert_eq!(
        float_keys(effects_table),
        rows_with("render_effects.", false)
    );
    assert_eq!(
        float_keys(effects_table.inclusions.as_ref().expect("set")),
        rows_with("render_effects.inclusions.", false)
    );
    assert_eq!(
        float_keys(effects_table.structure.as_ref().expect("set")),
        rows_with("render_effects.structure.", false)
    );
    assert_eq!(
        float_keys(base.crystal_axis_plan.as_ref().expect("set")),
        rows_with("crystal_axis_plan.", false)
    );

    for (name, set) in rows {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut file = base.clone();
            set(&mut file, bad);
            assert!(
                matches!(
                    parse(&raw(&file)),
                    Err(DesignFileError::InvalidField { field, .. }) if field == name
                ),
                "read {name} = {bad}"
            );
            assert!(
                matches!(
                    to_string(&file),
                    Err(DesignFileError::InvalidField { field, .. }) if field == name
                ),
                "write {name} = {bad}"
            );
        }
    }
}
