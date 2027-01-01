//! The parser of `explore`: one design, the run size, the range the tilt is rated over, the
//! switches of the run and the format of the report.
//!
//! `explore` takes one design file: its `--write-designs` folder would otherwise get the paths of
//! several designs under the same names. A regression run over a folder of designs is a shell
//! loop.

use super::{
    types::{BUDGET_NAMES, Command, ExploreArgs, FAMILY_NAMES, MaterialArg, ReportFormat},
    values::{Cursor, parse_count, parse_ri, set_material},
};
use pleochroma::{color::metrics::PATHS_TILT_RATING_DEFAULT_DEG, geometry::meet_solver::Block};
use pleochroma_cut_core::explore::{
    BudgetPreset, DEFAULT_MAX_PATHS, ExploreOptions, MAX_PATHS, MAX_STEPS, MoveFamily, Switch,
    TILT_RATING_WIDE_DEG,
};
use pleochroma_editor::optimize_view::parse_seed;
use std::{collections::BTreeSet, path::PathBuf};

/// The run size a `--budget` word names.
fn parse_budget_word(word: &str) -> Result<BudgetPreset, String> {
    let lower = word.trim().to_ascii_lowercase();
    BUDGET_NAMES
        .iter()
        .find(|(known, _)| *known == lower)
        .map(|(_, preset)| *preset)
        .ok_or_else(|| format!("unknown run size {word:?} (expected quick, standard or thorough)"))
}

/// The step count a `--steps` value names, 1 to the most moves one path holds.
fn parse_steps(text: &str) -> Result<usize, String> {
    parse_count("--steps", text)
        .ok()
        .filter(|count| (1..=MAX_STEPS).contains(count))
        .ok_or_else(|| format!("--steps needs a whole number from 1 to {MAX_STEPS}, got {text:?}"))
}

/// The range a `--rate-tilt` value names: 30 or 90 degrees.
fn parse_rate_tilt(text: &str) -> Result<u16, String> {
    match text.trim().parse::<u16>() {
        Ok(degrees)
            if degrees == PATHS_TILT_RATING_DEFAULT_DEG || degrees == TILT_RATING_WIDE_DEG =>
        {
            Ok(degrees)
        }
        _ => Err(format!(
            "--rate-tilt takes {PATHS_TILT_RATING_DEFAULT_DEG} or {TILT_RATING_WIDE_DEG} \
             degrees, got {text:?}"
        )),
    }
}

/// The path count a `--paths` value names, 1 to the most a run returns.
fn parse_paths(text: &str) -> Result<usize, String> {
    parse_count("--paths", text)
        .ok()
        .filter(|count| (1..=MAX_PATHS).contains(count))
        .ok_or_else(|| format!("--paths needs a whole number from 1 to {MAX_PATHS}, got {text:?}"))
}

/// A `yes` or `no` for `flag`.
fn parse_yes_no(flag: &str, word: &str) -> Result<bool, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "yes" | "on" | "true" => Ok(true),
        "no" | "off" | "false" => Ok(false),
        _ => Err(format!("{flag} takes yes or no, got {word:?}")),
    }
}

/// The move type a `--moves` word names: its name (`break-facets` is taken for `break`) or its
/// id, `M1` to `M12`.
fn parse_family(word: &str) -> Result<MoveFamily, String> {
    let lower = word.trim().to_ascii_lowercase().replace('_', "-");
    let lower = if lower == "break-facets" {
        "break".to_string()
    } else {
        lower
    };
    FAMILY_NAMES
        .iter()
        .find(|(known, family)| *known == lower || family.code().eq_ignore_ascii_case(&lower))
        .map(|(_, family)| *family)
        .ok_or_else(|| {
            let names: Vec<&str> = FAMILY_NAMES.iter().map(|(known, _)| *known).collect();
            format!(
                "unknown move type {word:?} (expected one of: {}, or M1 to M12)",
                names.join(", ")
            )
        })
}

/// The move types a `--moves` list names, each once.
fn parse_families(text: &str) -> Result<BTreeSet<MoveFamily>, String> {
    let mut families = BTreeSet::new();
    for word in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        families.insert(parse_family(word)?);
    }
    if families.is_empty() {
        return Err("--moves needs at least one move type, for example culet,split".to_string());
    }
    Ok(families)
}

/// The block a `--block` word names: `pavilion` or `crown`.
fn parse_block(word: &str) -> Result<Block, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "pavilion" => Ok(Block::Pavilion),
        "crown" => Ok(Block::Crown),
        _ => Err(format!(
            "unknown block {word:?} (expected pavilion or crown)"
        )),
    }
}

/// Parses the words after `explore`.
pub(super) fn parse_explore(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("explore", args);
    let mut designs = Vec::new();
    let mut material = None;
    let mut budget = BudgetPreset::Standard;
    let mut steps = None;
    let mut rate_tilt_deg = PATHS_TILT_RATING_DEFAULT_DEG;
    let mut paths = DEFAULT_MAX_PATHS;
    let mut seed = 0_u64;
    let mut options = ExploreOptions::default();
    let (mut json, mut csv, mut quiet) = (false, false, false);
    let (mut out, mut write_designs, mut db) = (None, None, None);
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
            "--budget" => budget = parse_budget_word(cursor.value("--budget")?)?,
            "--steps" => steps = Some(parse_steps(cursor.value("--steps")?)?),
            "--rate-tilt" => rate_tilt_deg = parse_rate_tilt(cursor.value("--rate-tilt")?)?,
            "--paths" => paths = parse_paths(cursor.value("--paths")?)?,
            "--seed" => seed = parse_seed(cursor.value("--seed")?)?,
            "--moves" | "--families" => {
                if options.families.is_some() {
                    return Err("give --moves once".to_string());
                }
                options.families = Some(parse_families(cursor.value(word)?)?);
            }
            "--block" => options.block = Some(parse_block(cursor.value("--block")?)?),
            "--keep-outline" => {
                let on = parse_yes_no(word, cursor.value(word)?)?;
                options.switches = options.switches.with(Switch::KeepOutline, on);
            }
            "--keep-meets" => {
                let on = parse_yes_no(word, cursor.value(word)?)?;
                options.switches = options.switches.with(Switch::KeepMeetPoints, on);
            }
            "--add-facets" => {
                let on = parse_yes_no(word, cursor.value(word)?)?;
                options.switches = options.switches.with(Switch::AddFacets, on);
            }
            "--remove-merge" => {
                let on = parse_yes_no(word, cursor.value(word)?)?;
                options.switches = options.switches.with(Switch::RemoveOrMerge, on);
            }
            "--table-crown" => {
                let on = parse_yes_no(word, cursor.value(word)?)?;
                options.switches = options.switches.with(Switch::ChangeTableAndCrown, on);
            }
            "--json" => json = true,
            "--csv" => csv = true,
            "--quiet" => quiet = true,
            "--out" => out = Some(cursor.path("--out")?),
            "--write-designs" => write_designs = Some(cursor.path("--write-designs")?),
            "--db" => db = Some(cursor.path("--db")?),
            other => cursor.design_word(other, &mut designs)?,
        }
    }
    if json && csv {
        return Err("give one of --json and --csv, not both".to_string());
    }
    let format = if json {
        ReportFormat::Json
    } else if csv {
        ReportFormat::Csv
    } else {
        ReportFormat::Text
    };
    let designs = cursor.require_designs(designs)?;
    let [design] = <[PathBuf; 1]>::try_from(designs).map_err(|several| {
        format!(
            "\"explore\" takes one design file, got {}: run it once for each design",
            several.len()
        )
    })?;
    Ok(Command::Explore(ExploreArgs {
        design,
        material,
        budget,
        steps,
        rate_tilt_deg,
        paths,
        seed,
        options,
        format,
        out,
        write_designs,
        quiet,
        db,
    }))
}
