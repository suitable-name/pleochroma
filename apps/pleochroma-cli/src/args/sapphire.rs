//! The parser of `sapphire`: the dopants of a lab-grown sapphire, its growth conditions and an
//! optional fixed Fermi level.

use super::{
    types::{Anneal, Command, SapphireArgs},
    values::Cursor,
};
use pleochroma::optics::chromophore::{Atmosphere, Growth};

/// The reference path of the color, in millimeters, when `--path-mm` is not given.
const DEFAULT_PATH_MM: f32 = 5.0;

/// The longest path `--path-mm` takes, in millimeters.
const MAX_PATH_MM: f64 = 1000.0;

/// The highest Fermi level `--fermi` takes, in eV: the band gap of sapphire is 9.31 eV, and the
/// command checks the exact gap against the data.
const MAX_FERMI_EV: f64 = 10.0;

/// An element symbol with its first letter in upper case and the rest in lower case.
fn element_symbol(word: &str) -> Option<String> {
    let mut chars = word.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    let valid = first.is_ascii_alphabetic()
        && rest.len() <= 1
        && rest.chars().all(|c| c.is_ascii_alphabetic());
    valid.then(|| {
        format!(
            "{}{}",
            first.to_ascii_uppercase(),
            rest.to_ascii_lowercase()
        )
    })
}

/// The element and the amount in ppma of a `--dopant EL=PPMA` value.
fn parse_dopant(text: &str) -> Result<(String, f64), String> {
    let wrong = || format!("--dopant needs ELEMENT=PPMA, for example Cr=20, got {text:?}");
    let (element, amount) = text.split_once('=').ok_or_else(wrong)?;
    let element = element_symbol(element.trim()).ok_or_else(wrong)?;
    let ppma = amount
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|ppma| ppma.is_finite() && *ppma > 0.0)
        .ok_or_else(|| {
            format!("--dopant needs an amount above 0 ppma for {element}, got {amount:?}")
        })?;
    Ok((element, ppma))
}

/// The atmosphere a `--atmosphere` word names (`strongly-oxidizing` is accepted too).
fn parse_atmosphere(word: &str) -> Result<Atmosphere, String> {
    let id = word.trim().to_ascii_lowercase().replace('-', "_");
    Atmosphere::from_id(&id).ok_or_else(|| {
        format!(
            "unknown atmosphere {word:?} (expected reducing, neutral, oxidizing or \
             strongly_oxidizing)"
        )
    })
}

/// The growth method a `--growth` word names.
fn parse_growth(word: &str) -> Result<Growth, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "melt" => Ok(Growth::Melt),
        "flux" => Ok(Growth::Flux),
        other => Err(format!("unknown growth {other:?} (expected melt or flux)")),
    }
}

/// The anneal an `--anneal` word names.
fn parse_anneal(word: &str) -> Result<Anneal, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "reducing" => Ok(Anneal::Reducing),
        "oxidizing" => Ok(Anneal::Oxidizing),
        "beryllium" => Ok(Anneal::Beryllium),
        other => Err(format!(
            "unknown anneal {other:?} (expected reducing, oxidizing or beryllium)"
        )),
    }
}

/// `--fermi`: a Fermi level in eV above the valence band.
fn parse_fermi(ev: f64) -> Result<f64, String> {
    if (0.0..=MAX_FERMI_EV).contains(&ev) {
        Ok(ev)
    } else {
        Err(format!(
            "--fermi needs eV from 0 to the band gap (9.31), got {ev}"
        ))
    }
}

/// `--path-mm`: the reference path in millimeters, above 0.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a path of at most 1000 mm is far inside the range of f32"
)]
fn parse_path_mm(mm: f64) -> Result<f32, String> {
    if mm > 0.0 && mm <= MAX_PATH_MM {
        Ok(mm as f32)
    } else {
        Err(format!(
            "--path-mm needs millimeters above 0 and at most {MAX_PATH_MM}, got {mm}"
        ))
    }
}

/// Parses the words after `sapphire`.
pub(super) fn parse_sapphire(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("sapphire", args);
    let mut dopants: Vec<(String, f64)> = Vec::new();
    let (mut atmosphere, mut growth) = (Atmosphere::default(), Growth::default());
    let (mut fermi_ev, mut path_mm) = (None, DEFAULT_PATH_MM);
    let mut anneals: Vec<Anneal> = Vec::new();
    let mut json = false;
    while let Some(word) = cursor.token() {
        match word {
            "--dopant" => {
                let (element, ppma) = parse_dopant(cursor.value("--dopant")?)?;
                if dopants.iter().any(|(known, _)| *known == element) {
                    return Err(format!(
                        "--dopant names {element} twice: give each element once"
                    ));
                }
                dopants.push((element, ppma));
            }
            "--atmosphere" => atmosphere = parse_atmosphere(cursor.value("--atmosphere")?)?,
            "--growth" => growth = parse_growth(cursor.value("--growth")?)?,
            "--fermi" => fermi_ev = Some(parse_fermi(cursor.number("--fermi")?)?),
            "--anneal" => {
                let anneal = parse_anneal(cursor.value("--anneal")?)?;
                if !anneals.contains(&anneal) {
                    anneals.push(anneal);
                }
            }
            "--path-mm" => path_mm = parse_path_mm(cursor.number("--path-mm")?)?,
            "--json" => json = true,
            other => {
                return Err(format!(
                    "unknown flag or word {other:?} for \"sapphire\" (see --help)"
                ));
            }
        }
    }
    if dopants.is_empty() {
        return Err(
            "\"sapphire\" needs at least one --dopant ELEMENT=PPMA, for example --dopant Cr=20 \
             (see --help)"
                .to_string(),
        );
    }
    Ok(Command::Sapphire(SapphireArgs {
        dopants,
        atmosphere,
        growth,
        fermi_ev,
        anneals,
        path_mm,
        json,
    }))
}
