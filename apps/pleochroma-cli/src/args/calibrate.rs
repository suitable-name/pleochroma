//! The words of `calibrate-precision`: one design library, the file to write and `--limit`.

use super::{
    types::{CalibratePrecisionArgs, Command},
    values::{Cursor, parse_count},
};

/// Parses the words after `calibrate-precision`.
pub(super) fn parse_calibrate_precision(args: &[String]) -> Result<Command, String> {
    let mut cursor = Cursor::new("calibrate-precision", args);
    let mut libraries = Vec::new();
    let mut out = None;
    let mut limit = None;
    while let Some(word) = cursor.token() {
        if word == "--out" {
            if out.replace(cursor.path("--out")?).is_some() {
                return Err("give --out once".to_string());
            }
        } else if word == "--limit" {
            let count = parse_count("--limit", cursor.value("--limit")?)?;
            if count == 0 {
                return Err("--limit needs a number of designs, at least 1".to_string());
            }
            if limit.replace(count).is_some() {
                return Err("give --limit once".to_string());
            }
        } else {
            cursor.design_word(word, &mut libraries)?;
        }
    }
    let Ok([library]) = <[_; 1]>::try_from(libraries) else {
        return Err("\"calibrate-precision\" needs one design library (see --help)".to_string());
    };
    let out =
        out.ok_or_else(|| "\"calibrate-precision\" needs --out PATH (see --help)".to_string())?;
    Ok(Command::CalibratePrecision(CalibratePrecisionArgs {
        library,
        out,
        limit,
    }))
}
