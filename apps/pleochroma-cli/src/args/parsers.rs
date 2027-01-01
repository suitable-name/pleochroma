//! One parser per command: the words after the command's name into its argument struct.

mod render_job;

pub(super) use render_job::parse_render_job;

use super::{
    batch::{Fan, fan_out},
    sky::SkyFlags,
    types::{
        CensusArgs, CensusBuiltins, CensusOutput, Command, ExportArgs, ExportFormat, InfoArgs,
        MaterialArg, MetricsArgs, Mode, OptimizeArgs, ReportFormat, ReportStyle, RetargetArgs,
        SnapLimit, SnapMeetsArgs, SolveArgs, SweepArgs, ValidateArgs,
    },
    values::{
        Cursor, parse_candidates, parse_count, parse_crown_fraction, parse_crown_mode,
        parse_export_format, parse_identify_ppm, parse_ids, parse_lighting,
        parse_max_move_fraction, parse_max_move_mm, parse_mode, parse_modes, parse_preset,
        parse_range, parse_ri, parse_row_share, parse_share_floor, parse_share_tolerance,
        parse_share_view, parse_shift_part, parse_targets, set_material,
    },
};
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET, DEFAULT_SNAP_MAX_MOVE_FRACTION, ObjectivePreset,
};
use pleochroma_editor::{
    metric_deltas::normalize_display_tilt_window_deg,
    optimize_view::{
        DEFAULT_BUDGET, DEFAULT_CANDIDATES, DEFAULT_STARTS, parse_budget, parse_seed, parse_starts,
    },
    retarget::CrownShift,
};
use pleochroma_formats::native::design::{DESIGN_EXTENSION, DESIGN_EXTENSION_DOTTED};
use std::path::PathBuf;

pub(super) fn parse_info(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("info", args);
    let (mut designs, mut json, mut out, mut out_dir, mut db) =
        (Vec::new(), false, None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--json" => json = true,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    let fan = Fan {
        command: "info",
        designs: cursor.require_designs(designs)?,
        out,
        out_dir,
        extension: if json { "json" } else { "txt" },
        style: ReportStyle::json_or_text(json),
    };
    fan_out(fan, |design, out| {
        Command::Info(InfoArgs {
            design,
            json,
            out,
            db: db.clone(),
        })
    })
}

pub(super) fn parse_solve(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("solve", args);
    let (mut designs, mut json, mut out, mut out_dir, mut db) =
        (Vec::new(), false, None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--json" => json = true,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    let fan = Fan {
        command: "solve",
        designs: cursor.require_designs(designs)?,
        out,
        out_dir,
        extension: DESIGN_EXTENSION,
        style: ReportStyle::json_or_text(json),
    };
    fan_out(fan, |design, out| {
        Command::Solve(SolveArgs {
            design,
            json,
            out,
            db: db.clone(),
        })
    })
}

pub(super) fn parse_metrics(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("metrics", args);
    let mut designs = Vec::new();
    let mut material = None;
    let mut tilt = false;
    let mut tilt_range_deg = None;
    let mut aset_grid = false;
    let mut ri_range = false;
    let mut pattern = false;
    let mut precision = false;
    let mut sky = SkyFlags::default();
    let (mut json, mut csv) = (false, false);
    let mut lighting = CANONICAL_LIGHTING_PRESET;
    let (mut out, mut out_dir, mut db) = (None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--material" => {
                let name = cursor.value("--material")?;
                set_material(&mut material, MaterialArg::Named(name.to_string()))?;
            }
            "--ri" => {
                let ri = parse_ri(cursor.number("--ri")?)?;
                set_material(&mut material, MaterialArg::Ri(ri))?;
            }
            "--tilt" => tilt = true,
            "--tilt-range" => {
                tilt_range_deg = Some(parse_tilt_range(cursor.value("--tilt-range")?)?);
            }
            "--aset-grid" => aset_grid = true,
            "--ri-range" => ri_range = true,
            "--pattern" => pattern = true,
            "--precision" => precision = true,
            "--json" => json = true,
            "--csv" => csv = true,
            "--lighting" => lighting = parse_lighting(cursor.value("--lighting")?)?,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other if sky.take(other, &mut cursor)? => {}
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    if json && csv {
        return Err("give one of --json and --csv, not both".to_string());
    }
    let sky = sky.finish(ri_range && csv, precision)?;
    if tilt_range_deg.is_some() && !tilt {
        return Err("--tilt-range needs --tilt".to_string());
    }
    if aset_grid && (json || csv) {
        return Err(
            "--aset-grid prints into the text report: leave out --json and --csv".to_string(),
        );
    }
    let (format, extension, style) = if json {
        (ReportFormat::Json, "json", ReportStyle::Json)
    } else if csv {
        (ReportFormat::Csv, "csv", ReportStyle::Csv)
    } else {
        (ReportFormat::Text, "txt", ReportStyle::Text)
    };
    let fan = Fan {
        command: "metrics",
        designs: cursor.require_designs(designs)?,
        out,
        out_dir,
        extension,
        style,
    };
    fan_out(fan, |design, out| {
        Command::Metrics(MetricsArgs {
            design,
            material: material.clone(),
            tilt,
            tilt_range_deg,
            aset_grid,
            ri_range,
            pattern,
            sky,
            precision,
            format,
            lighting,
            out,
            db: db.clone(),
        })
    })
}

/// The choices of `--tilt-range` as the usage error lists them; a test pins it to the list.
const TILT_RANGE_CHOICES_TEXT: &str = "15, 20, 30, 45, 60 or 90";

/// The range of `--tilt-range`: one of 15, 20, 30, 45, 60 or 90 degrees each way from table up.
fn parse_tilt_range(text: &str) -> Result<u8, String> {
    let offered = text.parse::<i64>().ok().filter(|degrees| {
        let normalized = normalize_display_tilt_window_deg(*degrees);
        // 90 is also what an unlisted value normalizes to, so it counts only when typed as 90.
        normalized != 90 || *degrees == 90
    });
    offered
        .map(normalize_display_tilt_window_deg)
        .ok_or_else(|| {
            format!("--tilt-range takes {TILT_RANGE_CHOICES_TEXT} degrees, not \"{text}\"")
        })
}

pub(super) fn parse_validate(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("validate", args);
    let mut designs = Vec::new();
    let mut material = None;
    let mut json = false;
    let (mut out, mut out_dir, mut db) = (None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--material" => {
                let name = cursor.value("--material")?;
                set_material(&mut material, MaterialArg::Named(name.to_string()))?;
            }
            "--ri" => {
                let ri = parse_ri(cursor.number("--ri")?)?;
                set_material(&mut material, MaterialArg::Ri(ri))?;
            }
            "--json" => json = true,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    let fan = Fan {
        command: "validate",
        designs: cursor.require_designs(designs)?,
        out,
        out_dir,
        extension: if json { "json" } else { "txt" },
        style: ReportStyle::json_or_text(json),
    };
    fan_out(fan, |design, out| {
        Command::Validate(ValidateArgs {
            design,
            json,
            material: material.clone(),
            out,
            db: db.clone(),
        })
    })
}

pub(super) fn parse_optimize(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("optimize", args);
    let mut designs = Vec::new();
    let mut preset = ObjectivePreset::Balanced;
    let mut budget = DEFAULT_BUDGET;
    let mut starts = DEFAULT_STARTS;
    let mut seed = 0_u64;
    let mut vary_anchored = false;
    let mut candidates = DEFAULT_CANDIDATES;
    let mut keep_look = false;
    let mut share_tolerance = None;
    let mut share_floor = None;
    let mut share_view = None;
    let mut row_search = false;
    let mut row_share = None;
    // The first tuning flag given, for the error when `--keep-look` is missing.
    let mut tuning_flag: Option<&'static str> = None;
    let mut json = false;
    let (mut out, mut out_dir, mut db) = (None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--preset" => preset = parse_preset(cursor.value("--preset")?)?,
            "--budget" => budget = parse_budget(cursor.value("--budget")?)?,
            "--starts" => starts = parse_starts(cursor.value("--starts")?)?,
            "--seed" => seed = parse_seed(cursor.value("--seed")?)?,
            "--vary-anchored" => vary_anchored = true,
            "--candidates" => candidates = parse_candidates(cursor.value("--candidates")?)?,
            "--keep-look" => keep_look = true,
            "--share-tolerance" => {
                share_tolerance = Some(parse_share_tolerance(cursor.number("--share-tolerance")?)?);
                tuning_flag.get_or_insert("--share-tolerance");
            }
            "--share-floor" => {
                share_floor = Some(parse_share_floor(cursor.number("--share-floor")?)?);
                tuning_flag.get_or_insert("--share-floor");
            }
            "--share-view" => {
                share_view = Some(parse_share_view(cursor.value("--share-view")?)?);
                tuning_flag.get_or_insert("--share-view");
            }
            "--row-search" => {
                row_search = true;
                tuning_flag.get_or_insert("--row-search");
            }
            "--row-share" => {
                row_share = Some(parse_row_share(cursor.number("--row-share")?)?);
                tuning_flag.get_or_insert("--row-share");
            }
            "--json" => json = true,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    if let (false, Some(flag)) = (keep_look, tuning_flag) {
        return Err(format!("{flag} needs --keep-look."));
    }
    let fan = Fan {
        command: "optimize",
        designs: cursor.require_designs(designs)?,
        out,
        out_dir,
        extension: DESIGN_EXTENSION,
        style: ReportStyle::json_or_text(json),
    };
    fan_out(fan, |design, out| {
        Command::Optimize(OptimizeArgs {
            design,
            preset,
            budget,
            starts,
            seed,
            vary_anchored,
            candidates,
            keep_look,
            share_tolerance,
            share_floor,
            share_view,
            row_search,
            row_share,
            json,
            out,
            db: db.clone(),
        })
    })
}

pub(super) fn parse_retarget(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("retarget", args);
    let mut designs = Vec::new();
    let mut target = None;
    let mut mode = Mode::Shift;
    let mut crown = CrownShift::default();
    let (mut fraction_given, mut ratio_given, mut follow_given) = (false, false, false);
    let mut preset = ObjectivePreset::Balanced;
    let mut range_deg = None;
    let mut budget = None;
    let mut seed = 0_u64;
    let mut keep_look = true;
    let mut girdle_allowance = false;
    let mut json = false;
    let (mut out, mut out_dir, mut db) = (None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--material" => {
                let name = cursor.value("--material")?;
                set_material(&mut target, MaterialArg::Named(name.to_string()))?;
            }
            "--ri" => {
                let ri = parse_ri(cursor.number("--ri")?)?;
                set_material(&mut target, MaterialArg::Ri(ri))?;
            }
            "--mode" => mode = parse_mode(cursor.value("--mode")?)?,
            "--crown-fraction" => {
                crown.fraction = parse_crown_fraction(cursor.number("--crown-fraction")?)?;
                // An explicit rule: it replaces the default of following the pavilion.
                crown.follow_pavilion = false;
                fraction_given = true;
            }
            "--crown-ratio" => {
                crown.scale_by_ratio = true;
                crown.follow_pavilion = false;
                ratio_given = true;
            }
            // The default, accepted so a script can say so.
            "--crown-follow" => {
                crown.follow_pavilion = true;
                follow_given = true;
            }
            "--preset" => preset = parse_preset(cursor.value("--preset")?)?,
            "--range" => range_deg = Some(parse_range(cursor.number("--range")?)?),
            "--budget" => budget = Some(parse_budget(cursor.value("--budget")?)?),
            "--seed" => seed = parse_seed(cursor.value("--seed")?)?,
            "--no-keep-look" => keep_look = false,
            "--girdle-allowance" => girdle_allowance = true,
            "--json" => json = true,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    if usize::from(fraction_given) + usize::from(ratio_given) + usize::from(follow_given) > 1 {
        return Err(
            "give one of --crown-follow, --crown-fraction F and --crown-ratio, not several"
                .to_string(),
        );
    }
    let designs = cursor.require_designs(designs)?;
    let target = target.ok_or_else(|| {
        "\"retarget\" needs the material to retarget for: --material NAME or --ri N (see --help)"
            .to_string()
    })?;
    let fan = Fan {
        command: "retarget",
        designs,
        out,
        out_dir,
        extension: DESIGN_EXTENSION,
        style: ReportStyle::json_or_text(json),
    };
    fan_out(fan, |design, out| {
        Command::Retarget(RetargetArgs {
            design,
            target: target.clone(),
            mode,
            crown,
            preset,
            range_deg,
            budget,
            seed,
            keep_look,
            girdle_allowance,
            json,
            out,
            db: db.clone(),
        })
    })
}

/// The materials `census` retargets to when `--targets` is not given.
const DEFAULT_CENSUS_TARGETS: [&str; 5] = [
    "Diamond",
    "Sapphire",
    "Quartz",
    "Cubic Zirconia",
    "Tourmaline",
];

/// The search budget `census` gives the optimize mode when `--budget` is not given.
const DEFAULT_CENSUS_BUDGET: usize = 100;

pub(super) fn parse_census(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("census", args);
    let mut files = Vec::new();
    let mut builtins = CensusBuiltins::default();
    let mut output = CensusOutput::default();
    let mut all = false;
    let (mut db, mut out, mut out_dir) = (None, None, None);
    let mut ids = Vec::new();
    let (mut limit, mut offset) = (None, 0_usize);
    let mut targets = None;
    let mut modes = None;
    let mut crown = CrownShift::default();
    let mut budget = DEFAULT_CENSUS_BUDGET;
    let mut identify_ppm = None;
    let mut shift_part = None;
    while let Some(word) = cursor.token() {
        match word {
            "--templates" => builtins.templates = true,
            "--fixtures" => builtins.fixtures = true,
            "--all" => all = true,
            "--timings" => output.timings = true,
            "--json" => output.json = true,
            "--db" => db = Some(cursor.path("--db")?),
            "--ids" => ids = parse_ids(cursor.value("--ids")?)?,
            "--limit" => limit = Some(parse_count("--limit", cursor.value("--limit")?)?),
            "--offset" => offset = parse_count("--offset", cursor.value("--offset")?)?,
            "--targets" => targets = Some(parse_targets(cursor.value("--targets")?)?),
            "--modes" => modes = Some(parse_modes(cursor.value("--modes")?)?),
            "--crown" => crown = parse_crown_mode(cursor.value("--crown")?)?,
            "--budget" => budget = parse_budget(cursor.value("--budget")?)?,
            "--identify-ppm" => {
                identify_ppm = Some(parse_identify_ppm(cursor.number("--identify-ppm")?)?);
            }
            "--shift-part" => {
                shift_part = Some(parse_shift_part(cursor.number("--shift-part")?)?);
            }
            "--out" => out = Some(cursor.path("--out")?),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            other => cursor.design_word(other, &mut files)?,
        }
    }
    if all && !ids.is_empty() {
        return Err("give one of --all and --ids, not both".to_string());
    }
    if (all || !ids.is_empty()) && db.is_none() {
        return Err("--all and --ids read a design library: give --db FILE".to_string());
    }
    if db.is_some() && !all && ids.is_empty() {
        return Err("--db needs --all or --ids LIST for the designs to measure".to_string());
    }
    if files.is_empty() && builtins == CensusBuiltins::default() && db.is_none() {
        return Err(
            "\"census\" needs designs to measure: --templates, --fixtures, design files or \
             --db FILE with --all or --ids (see --help)"
                .to_string(),
        );
    }
    let modes = modes.unwrap_or_else(|| vec![Mode::Shift]);
    if identify_ppm.is_some() && modes != [Mode::Shift] {
        return Err(
            "--identify-ppm is an experiment of the shift mode: leave --modes at shift".to_string(),
        );
    }
    Ok(Command::Census(CensusArgs {
        files,
        builtins,
        db,
        all,
        ids,
        limit,
        offset,
        targets: targets.unwrap_or_else(|| {
            DEFAULT_CENSUS_TARGETS
                .iter()
                .map(|name| MaterialArg::Named((*name).to_string()))
                .collect()
        }),
        modes,
        crown,
        budget,
        identify_ppm,
        shift_part,
        output,
        out,
        out_dir,
    }))
}

pub(super) fn parse_sweep(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("sweep", args);
    let mut designs = Vec::new();
    let mut tier = None;
    let (mut from_deg, mut to_deg, mut step_deg) = (None, None, None);
    let mut tilt = false;
    let (mut csv, mut out_dir) = (None, None);
    let mut json = false;
    let mut material = None;
    let mut db = None;
    while let Some(word) = cursor.token() {
        match word {
            "--tier" => tier = Some(cursor.value("--tier")?.to_string()),
            "--from" => from_deg = Some(cursor.number("--from")?),
            "--to" => to_deg = Some(cursor.number("--to")?),
            "--step" => step_deg = Some(cursor.number("--step")?),
            "--tilt" => tilt = true,
            "--csv" => csv = Some(("--csv", cursor.path("--csv")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--json" => json = true,
            "--material" => {
                let name = cursor.value("--material")?;
                set_material(&mut material, MaterialArg::Named(name.to_string()))?;
            }
            "--ri" => {
                let ri = parse_ri(cursor.number("--ri")?)?;
                set_material(&mut material, MaterialArg::Ri(ri))?;
            }
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    let designs = cursor.require_designs(designs)?;
    let missing = |flag: &str| format!("\"sweep\" needs {flag} (see --help)");
    let tier = tier.ok_or_else(|| missing("--tier NAME"))?;
    let from_deg = from_deg.ok_or_else(|| missing("--from ANGLE"))?;
    let to_deg = to_deg.ok_or_else(|| missing("--to ANGLE"))?;
    let step_deg = step_deg.ok_or_else(|| missing("--step DEGREES"))?;
    let fan = Fan {
        command: "sweep",
        designs,
        out: csv,
        out_dir,
        extension: "csv",
        style: ReportStyle::json_or_text(json),
    };
    fan_out(fan, |design, csv| {
        Command::Sweep(SweepArgs {
            design,
            tier: tier.clone(),
            from_deg,
            to_deg,
            step_deg,
            tilt,
            csv,
            json,
            material: material.clone(),
            db: db.clone(),
        })
    })
}

/// `snap-meets`: the design files, the limit (the default share of the stone's size unless
/// `--max-move` or `--max-move-fraction` gives one) and where the result goes. An output
/// (`--out` or `--out-dir`) is required unless `--dry-run` is given.
pub(super) fn parse_snap_meets(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("snap-meets", args);
    let mut designs = Vec::new();
    let (mut max_move_mm, mut max_move_fraction) = (None, None);
    let mut dry_run = false;
    let (mut out, mut out_dir, mut db) = (None, None, None);
    while let Some(word) = cursor.token() {
        match word {
            "--max-move" => {
                max_move_mm = Some(parse_max_move_mm(cursor.number("--max-move")?)?);
            }
            "--max-move-fraction" => {
                max_move_fraction = Some(parse_max_move_fraction(
                    cursor.number("--max-move-fraction")?,
                )?);
            }
            "--dry-run" => dry_run = true,
            "--out" => out = Some(("--out", cursor.path("--out")?)),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    let designs = cursor.require_designs(designs)?;
    let limit = match (max_move_mm, max_move_fraction) {
        (Some(_), Some(_)) => {
            return Err(
                "give one of --max-move MM and --max-move-fraction F, not both".to_string(),
            );
        }
        (Some(mm), None) => SnapLimit::Millimeters(mm),
        (None, Some(fraction)) => SnapLimit::Fraction(fraction),
        (None, None) => SnapLimit::Fraction(DEFAULT_SNAP_MAX_MOVE_FRACTION),
    };
    if !dry_run && out.is_none() && out_dir.is_none() {
        return Err(format!(
            "\"snap-meets\" needs --out FILE{DESIGN_EXTENSION_DOTTED} (--out-dir DIR for several \
             designs), or --dry-run to only report what would move (see --help)"
        ));
    }
    let fan = Fan {
        command: "snap-meets",
        designs,
        out,
        out_dir,
        extension: DESIGN_EXTENSION,
        style: ReportStyle::Text,
    };
    fan_out(fan, |design, out| {
        Command::SnapMeets(SnapMeetsArgs {
            design,
            limit,
            dry_run,
            out,
            db: db.clone(),
        })
    })
}

pub(super) fn parse_export(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("export", args);
    let mut designs = Vec::new();
    let mut format = None;
    let mut out: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut db = None;
    let mut date = None;
    while let Some(word) = cursor.token() {
        match word {
            "--format" => format = Some(parse_export_format(cursor.value("--format")?)?),
            "--out" => out = Some(cursor.path("--out")?),
            "--out-dir" => out_dir = Some(cursor.path("--out-dir")?),
            "--db" => db = Some(cursor.path("--db")?),
            "--date" => date = Some(cursor.value("--date")?.to_string()),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    let designs = cursor.require_designs(designs)?;
    if out.is_none() && out_dir.is_none() {
        return Err(
            "\"export\" needs --out FILE, or --out-dir DIR for several designs (see --help)"
                .to_string(),
        );
    }
    // `--out-dir` names no file, so the format cannot come from the name there.
    let format = format
        .or_else(|| {
            out.as_ref()
                .and_then(|path| ExportFormat::from_file_name(&path.to_string_lossy()))
        })
        .ok_or_else(|| {
            format!(
                "\"export\" needs --format asc|{DESIGN_EXTENSION}|gcs|html|pdf, or an --out file \
                 ending in .asc, {DESIGN_EXTENSION_DOTTED}, .gcs, .html or .pdf (see --help)"
            )
        })?;
    let fan = Fan {
        command: "export",
        designs,
        out: out.map(|file| ("--out", file)),
        out_dir,
        extension: format.extension(),
        style: ReportStyle::Text,
    };
    fan_out(fan, |design, out| {
        Command::Export(ExportArgs {
            design,
            format,
            // Always given: the line named `--out`, or `--out-dir` made one for each design.
            out: out.unwrap_or_default(),
            db: db.clone(),
            date: date.clone(),
        })
    })
}
