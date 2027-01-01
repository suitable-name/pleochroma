//! The pitch of the table-up view has one definition,
//! `pleochroma::optics::raytracer::camera::FACE_UP_PITCH`.
//!
//! The rule reads the production Rust sources and the Slint files of `crates/` and `apps/`
//! and looks at expressions tied to a camera pitch, not at numbers in general:
//!
//! - a statement is tied when one of its names, or the name of a function or `let` block around
//!   it, holds the word `pitch` (a light's pitch and a row or line pitch of a layout are not
//!   the camera's);
//! - in such a statement a value within reach of the pole is a finding, however it is spelled:
//!   `FRAC_PI_2`, a float of 1.469 to 1.5709 rad (the earlier drag stop 1.48 among them), the
//!   same angle in degrees before `to_radians`, or a local constant that holds one. An operand
//!   of `+` or `-` beside a name is a formula (`90.0 - tilt`), not a stated pitch;
//! - anywhere, a yaw of `0.0` followed by a quarter turn is the table-up pose written out.
//!
//! What must stay is a row of [`ROWS`] with its reason; a row that matches nothing fails.
//! [`SITES`] names where the shared definition must be found in use.

mod fixtures;
pub mod lex;

use std::path::Path;

use lex::{Language, Literal, Statement, is_name, literal, statements, tokens};
use pleochroma_rules::{Scan, code_view, production_part};

/// The shared definition.
const SHARED: &str = "FACE_UP_PITCH";
/// The one file that declares it.
const DEFINITION: &str = "crates/pleochroma/src/optics/raytracer/camera.rs";
/// Out of the rule's reach: projects outside the workspace's scope, and the rules themselves.
const OUTSIDE: [&str; 3] = [
    concat!("crates/pleochroma-a", "i/"),
    concat!("apps/pleochroma-train", "er/"),
    "crates/pleochroma-rules/",
];

/// One production file, its comments, literal texts and test items gone.
struct Source {
    path: String,
    language: Language,
    tokens: Vec<String>,
}

impl Source {
    fn new(path: &str, text: &str) -> Self {
        let slint = Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "slint");
        let (language, code) = if slint {
            (Language::Slint, code_view(path, text))
        } else {
            (Language::Rust, production_part(text))
        };
        Self {
            path: path.to_owned(),
            language,
            tokens: tokens(&code, language),
        }
    }
}

/// One stated pitch.
struct Finding {
    path: String,
    found: String,
    expression: String,
}

/// A stated pitch that stays.
struct Row {
    path: &'static str,
    found: &'static str,
    reason: &'static str,
}

/// An expression that must use the shared definition, at least `times` times.
struct Site {
    path: &'static str,
    expression: &'static str,
    times: usize,
}

const ROWS: &[Row] = &[
    Row {
        path: DEFINITION,
        found: "FRAC_PI_2",
        reason: "the definition itself",
    },
    Row {
        path: "crates/pleochroma-web-core/src/settings/session.rs",
        found: "LEGACY_DRAG_STOP",
        reason: "versioned migration: a browser record below version 2 holds the earlier stop",
    },
    Row {
        path: "crates/pleochroma-vault/src/model/design_lighting/values.rs",
        found: "1.55",
        reason: "PITCH_RANGE_RAD is the elevation range of the light, not a camera pitch",
    },
];

const fn site(path: &'static str, expression: &'static str, times: usize) -> Site {
    Site {
        path,
        expression,
        times,
    }
}

const SITES: &[Site] = &[
    site(
        DEFINITION,
        "pub const FACE_UP_PITCH: f32 = std::f32::consts::FRAC_PI_2;",
        1,
    ),
    // The built-in view of the Grading tray.
    site(
        "apps/pleochroma-cut/src/settings/model/lighting_preset.rs",
        "camera_pitch: Some(pleochroma::optics::raytracer::camera::FACE_UP_PITCH)",
        1,
    ),
    // The limits of a stored or restored pitch.
    site(
        "apps/pleochroma-cut/src/gui/render/lighting_presets/apply.rs",
        "pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH)",
        2,
    ),
    site(
        "apps/pleochroma-cut/src/gui/render/render_export/queue/overlay.rs",
        "pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH)",
        1,
    ),
    site(
        "crates/pleochroma-web-core/src/settings.rs",
        ".clamp(-FACE_UP_PITCH, FACE_UP_PITCH)",
        1,
    ),
    site(
        "crates/pleochroma-editor/src/compare_view/session.rs",
        "pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH)",
        1,
    ),
    // Both stops of the browser's orbit drag, and the value behind them.
    site(
        "apps/pleochroma-web/ui/views/render.slint",
        "AppModel.pitch = Math.max(-AppModel.pitch-limit, \
         Math.min(AppModel.pitch-limit, AppModel.pitch));",
        1,
    ),
    site(
        "apps/pleochroma-web/ui/models/app_model.slint",
        "in property <float> pitch-limit: 0;",
        1,
    ),
    site(
        "apps/pleochroma-web/src/app/push.rs",
        "model.set_pitch_limit(FACE_UP_PITCH)",
        1,
    ),
    // The table-up poses.
    site(
        "crates/pleochroma-solid/src/preview/camera.rs",
        "StandardView::Top => (0.0, FACE_UP_PITCH)",
        1,
    ),
    site(
        "crates/pleochroma-solid/src/preview/camera.rs",
        "StandardView::Bottom => (0.0, -FACE_UP_PITCH)",
        1,
    ),
    site(
        "crates/pleochroma-solid/src/preview/camera.rs",
        "wrap_angle(pose.pitch).abs() > FACE_UP_PITCH",
        1,
    ),
    site(
        "apps/pleochroma-cut/src/bridge/preview_render.rs",
        "Self::Top => pleochroma::optics::raytracer::camera::FACE_UP_PITCH",
        1,
    ),
    site(
        "apps/pleochroma-web/src/editor/paths/gallery.rs",
        "pitch: FACE_UP_PITCH",
        1,
    ),
    site(
        "apps/pleochroma-cut/src/gui/render_jobs/check_set.rs",
        "scene.pitch = FACE_UP_PITCH;",
        1,
    ),
    site(
        "apps/pleochroma-cut/src/gui/batch/material_choice.rs",
        "= [FACE_UP_PITCH,",
        1,
    ),
    site(
        "apps/pleochroma-cut/src/bridge/render_thread/metrics_worker.rs",
        "[0.0, FACE_UP_PITCH,",
        1,
    ),
    site(
        "apps/pleochroma-cli/src/commands/metrics.rs",
        "0.0, FACE_UP_PITCH",
        2,
    ),
    site(
        "apps/pleochroma-cli/src/commands/metrics/sky_report.rs",
        "(0.0, FACE_UP_PITCH)",
        2,
    ),
    site(
        "apps/pleochroma-cli/src/commands/metrics/precision.rs",
        "(0.0, FACE_UP_PITCH)",
        1,
    ),
    site(
        "apps/pleochroma-worker/src/serve/pattern_score.rs",
        "0.0, FACE_UP_PITCH",
        1,
    ),
    site(
        "crates/pleochroma-web-core/src/solve/optical.rs",
        "(0.0, FACE_UP_PITCH)",
        1,
    ),
    site(
        "crates/pleochroma-editor/src/rating.rs",
        "0.0, FACE_UP_PITCH",
        1,
    ),
    site(
        "crates/pleochroma-editor/src/retarget/metrics.rs",
        "0.0, FACE_UP_PITCH",
        1,
    ),
    site(
        "crates/pleochroma-editor/src/ri_range.rs",
        "rate((0.0, FACE_UP_PITCH))",
        1,
    ),
    site(
        "crates/pleochroma-cut-core/src/explore/score.rs",
        "let pitch = FACE_UP_PITCH;",
        1,
    ),
    site(
        "crates/pleochroma-cut-core/src/explore/sense_measurement.rs",
        "0.0, FACE_UP_PITCH",
        1,
    ),
    site(
        "crates/pleochroma-cut-core/src/optimize/objective.rs",
        "let pitch = FACE_UP_PITCH;",
        1,
    ),
    site(
        "crates/pleochroma-cut-core/src/optimize/objective.rs",
        "0.0, FACE_UP_PITCH",
        1,
    ),
    site(
        "crates/pleochroma/src/color/metrics/pose_batch.rs",
        "(0.0, FACE_UP_PITCH)",
        1,
    ),
];

/// The lower-case words of a name: `camera_pitch`, `pitch-limit`, `PitchLimit`.
fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut lower = false;
    for c in name.chars() {
        if c == '_' || c == '-' || (c.is_uppercase() && lower) {
            out.push(String::new());
        }
        lower = c.is_lowercase();
        if c != '_'
            && c != '-'
            && let Some(word) = out.last_mut()
        {
            word.extend(c.to_lowercase());
        }
    }
    out.retain(|word| !word.is_empty());
    out
}

/// The names of a statement and of the functions around it that hold the word `pitch`.
fn pitch_names(statement: &Statement) -> impl Iterator<Item = Vec<String>> {
    statement
        .tokens
        .iter()
        .chain(&statement.functions)
        .filter(|token| is_name(token))
        .map(|token| words(token))
        .filter(|words| words.iter().any(|w| w == "pitch" || w == "pitches"))
}

fn has(words: &[String], any: &[&str]) -> bool {
    words.iter().any(|word| any.contains(&word.as_str()))
}

/// Whether the statement is about a camera pitch.
fn is_about_the_camera(statement: &Statement) -> bool {
    let mut camera = false;
    for name in pitch_names(statement) {
        if has(&name, &["light", "fill"]) {
            return false;
        }
        camera |= !has(&name, &["row", "line", "tier", "job", "note"]);
    }
    camera
}

fn is_in_degrees(statement: &Statement) -> bool {
    pitch_names(statement).any(|name| has(&name, &["deg", "degrees"]))
}

fn is_near_the_pole(radians: f64) -> bool {
    (1.469..=1.5709).contains(&radians.abs())
}

/// Whether `number` reaches the pole, read as radians or, where `degrees` can apply, degrees.
fn reaches_the_pole(number: Literal, converted: bool, degree_names: bool) -> bool {
    let as_degrees = is_near_the_pole(number.value.to_radians());
    if converted || number.degrees {
        return as_degrees;
    }
    is_near_the_pole(number.value) || (degree_names && as_degrees)
}

fn is_to_radians(tail: &[String]) -> bool {
    tail.iter()
        .take(4)
        .map(String::as_str)
        .eq([".", "to_radians", "(", ")"])
}

/// Whether the tokens `start..=end` are an operand of `+` or `-` beside a name.
fn is_part_of_a_formula(tokens: &[String], start: usize, end: usize) -> bool {
    let at = |index: usize| tokens.get(index).map_or("", String::as_str);
    let operator = |index: usize| matches!(at(index), "+" | "-");
    let name = |index: usize| is_name(at(index)) && at(index) != "return";
    let after = operator(end + 1) && name(end + 2);
    let before = start >= 2 && operator(start - 1) && name(start - 2);
    after || before
}

/// The first token of the path that ends at `end` (`std::f32::consts::FRAC_PI_2`).
fn path_start(tokens: &[String], end: usize) -> usize {
    let mut start = end;
    while start >= 3 && tokens[start - 1] == ":" && tokens[start - 2] == ":" {
        start -= 3;
    }
    start
}

/// Whether the token at `at` states a pitch at the pole by itself.
fn states_the_pole(tokens: &[String], at: usize, language: Language, degree_names: bool) -> bool {
    let token = tokens[at].as_str();
    if token == "FRAC_PI_2" {
        return !is_part_of_a_formula(tokens, path_start(tokens, at), at);
    }
    let Some(number) = literal(token, language) else {
        return false;
    };
    if language == Language::Rust && !number.float {
        return false;
    }
    let converted = is_to_radians(&tokens[at + 1..]);
    let end = if converted { at + 4 } else { at };
    reaches_the_pole(number, converted, degree_names) && !is_part_of_a_formula(tokens, at, end)
}

/// A constant, binding or property whose value is at the pole.
struct Held {
    name: String,
    /// The functions around a `let`; empty for what the whole file sees.
    functions: Vec<String>,
}

/// The name a statement declares, and where its value starts.
fn declaration(statement: &Statement, language: Language) -> Option<(usize, usize, bool)> {
    let tokens = &statement.tokens;
    let find = |from: usize, wanted: &str| {
        let found = tokens
            .get(from..)?
            .iter()
            .position(|token| token == wanted)?;
        Some(from + found)
    };
    if language == Language::Slint {
        let property = find(0, "property")?;
        let name = find(property, ">")? + 1;
        return Some((name, find(name, ":")? + 1, false));
    }
    let keyword = tokens
        .iter()
        .position(|token| matches!(token.as_str(), "const" | "static" | "let"))?;
    let skipped = usize::from(tokens.get(keyword + 1).is_some_and(|t| t == "mut"));
    let name = keyword + 1 + skipped;
    let local = tokens[keyword] == "let";
    Some((name, find(name, "=")? + 1, local))
}

/// The declaration of a value at the pole, if the statement is one.
fn held_by(statement: &Statement, language: Language) -> Option<Held> {
    let (name, value, local) = declaration(statement, language)?;
    let tokens = &statement.tokens;
    let name = tokens.get(name).filter(|t| is_name(t) && *t != "fn")?;
    let mut value = tokens.get(value..)?;
    if value.first().is_some_and(|sign| sign == "-") {
        value = &value[1..];
    }
    let (first, rest) = value.split_first()?;
    let pole = if value.last().is_some_and(|t| t == "FRAC_PI_2") {
        value.iter().all(|t| is_name(t) || t == ":")
    } else {
        let number = literal(first, language)?;
        let converted = rest.len() == 4 && is_to_radians(rest);
        let degree_name = has(&words(name), &["deg", "degrees"]);
        (rest.is_empty() || converted) && reaches_the_pole(number, converted, degree_name)
    };
    (pole && name != SHARED).then(|| Held {
        name: name.clone(),
        functions: if local {
            statement.functions.clone()
        } else {
            Vec::new()
        },
    })
}

/// The quarter turn that follows a yaw of zero in `tokens`.
fn table_up_pose(tokens: &[String], language: Language) -> Option<String> {
    let zero = |token: &String| {
        literal(token, language).is_some_and(|n| n.float && n.value.abs() < f64::EPSILON)
    };
    for (at, token) in tokens.iter().enumerate() {
        if !zero(token) || tokens.get(at + 1).is_none_or(|t| t != ",") {
            continue;
        }
        let mut next = at + 2;
        next += usize::from(tokens.get(next).is_some_and(|t| t == "-"));
        let separates = |index: usize| tokens.get(index).is_some_and(|t| t == ":");
        while separates(next + 1) && separates(next + 2) {
            next += 3;
        }
        let Some(value) = tokens.get(next) else {
            continue;
        };
        let degrees = literal(value, language).is_some_and(|n| (n.value - 90.0).abs() < 0.001);
        let end = if degrees && is_to_radians(&tokens[next + 1..]) {
            next + 4
        } else if value == "FRAC_PI_2" {
            next
        } else {
            continue;
        };
        if tokens.get(end + 1).is_some_and(|t| t == "," || t == ")") {
            return Some(value.clone());
        }
    }
    None
}

/// What one statement states.
fn stated_in(path: &str, statement: &Statement, language: Language, held: &[Held]) -> Vec<String> {
    let tokens = &statement.tokens;
    let mut found = Vec::new();
    let declares = tokens
        .windows(2)
        .any(|pair| pair[0] == "const" && pair[1] == SHARED);
    if declares && path != DEFINITION {
        found.push(format!("const {SHARED}"));
    }
    if !is_about_the_camera(statement) {
        found.extend(table_up_pose(tokens, language));
        return found;
    }
    let degree_names = is_in_degrees(statement);
    let own = declaration(statement, language).map(|(name, ..)| name);
    for (at, token) in tokens.iter().enumerate() {
        let named = own != Some(at)
            && held.iter().any(|constant| {
                constant.name == *token && statement.functions.starts_with(&constant.functions)
            });
        if named || states_the_pole(tokens, at, language, degree_names) {
            found.push(token.clone());
        }
    }
    found
}

/// The findings of one file and how many of its statements are about a camera pitch.
fn findings_in(source: &Source) -> (Vec<Finding>, usize) {
    let statements = statements(&source.tokens);
    let held: Vec<Held> = statements
        .iter()
        .filter_map(|statement| held_by(statement, source.language))
        .collect();
    let mut findings = Vec::new();
    for statement in &statements {
        for found in stated_in(&source.path, statement, source.language, &held) {
            findings.push(Finding {
                path: source.path.clone(),
                found,
                expression: statement.tokens.join(" "),
            });
        }
    }
    let about = statements.iter().filter(|s| is_about_the_camera(s)).count();
    (findings, about)
}

fn occurrences(tokens: &[String], wanted: &[String]) -> usize {
    if wanted.is_empty() {
        return 0;
    }
    tokens
        .windows(wanted.len())
        .filter(|w| *w == wanted)
        .count()
}

/// The sites that do not use the shared definition, or do not import it from the camera.
fn site_problems(sources: &[Source], sites: &[Site]) -> Vec<String> {
    let mut problems = Vec::new();
    for wanted in sites {
        let Some(source) = sources.iter().find(|s| s.path == wanted.path) else {
            problems.push(format!("{}: the file of a site was not read", wanted.path));
            continue;
        };
        let expression = tokens(wanted.expression, source.language);
        let count = occurrences(&source.tokens, &expression);
        if count < wanted.times {
            problems.push(format!(
                "{}: `{}` found {count} times, wanted {}",
                wanted.path, wanted.expression, wanted.times
            ));
        }
        let imported = ["camera::FACE_UP_PITCH", "camera::{FACE_UP_PITCH"]
            .iter()
            .any(|path| occurrences(&source.tokens, &tokens(path, source.language)) > 0);
        if source.language == Language::Rust && source.path != DEFINITION && !imported {
            problems.push(format!(
                "{}: {SHARED} is not the camera's: no `camera::{SHARED}` path",
                wanted.path
            ));
        }
    }
    problems
}

/// Every problem of `sources`: an empty scan, a site, a finding without a row, a stale row.
fn problems(sources: &[Source], rows: &[Row], sites: &[Site]) -> Vec<String> {
    let mut problems = site_problems(sources, sites);
    if sources.is_empty() {
        problems.push("the scan read no file".to_owned());
    }
    let mut used = vec![false; rows.len()];
    for finding in sources.iter().flat_map(|source| findings_in(source).0) {
        let row = rows
            .iter()
            .position(|row| row.path == finding.path && row.found == finding.found);
        let Some(row) = row else {
            problems.push(format!(
                "{}: states a pitch of its own, `{}` in `{}`",
                finding.path, finding.found, finding.expression
            ));
            continue;
        };
        used[row] = true;
    }
    for (row, used) in rows.iter().zip(used) {
        if !used || row.reason.trim().is_empty() {
            problems.push(format!(
                "row matches nothing or has no reason: {}: {}",
                row.path, row.found
            ));
        }
    }
    problems
}

/// The path prefixes of the modules that `path` declares for test builds only.
pub fn gated_modules(path: &str, text: &str) -> Vec<String> {
    let declared = |code: &str| -> Vec<String> {
        code.lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace().skip_while(|word| *word != "mod");
                words.nth(1)?.strip_suffix(';').map(str::to_owned)
            })
            .collect()
    };
    let shipped = declared(&production_part(text));
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let folder = if matches!(file, "mod.rs" | "lib.rs" | "main.rs") {
        folder.to_owned()
    } else {
        path.trim_end_matches(".rs").to_owned()
    };
    declared(&code_view(path, text))
        .into_iter()
        .filter(|name| !shipped.contains(name))
        .flat_map(|name| [format!("{folder}/{name}.rs"), format!("{folder}/{name}/")])
        .collect()
}

/// The production sources among `files`: the Rust below a `src/` and every Slint file.
fn production_sources(files: &[(String, String)]) -> Vec<Source> {
    let extension = |path: &str, wanted: &str| {
        Path::new(path)
            .extension()
            .is_some_and(|found| found == wanted)
    };
    let gated: Vec<String> = files
        .iter()
        .filter(|(path, _)| extension(path, "rs"))
        .flat_map(|(path, text)| gated_modules(path, text))
        .collect();
    files
        .iter()
        .filter(|(path, _)| {
            let rust = extension(path, "rs") && path.contains("/src/");
            (rust || extension(path, "slint"))
                && !path.contains("/tests/")
                && !OUTSIDE.iter().any(|out| path.starts_with(out))
                && !gated.iter().any(|test| path.starts_with(test.as_str()))
        })
        .map(|(path, text)| Source::new(path, text))
        .collect()
}

#[test]
fn the_face_up_pitch_has_one_definition() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let files: Vec<(String, String)> = Scan::new(&workspace)
        .dir("crates")
        .dir("apps")
        .walk()
        .expect("the workspace sources are readable")
        .iter()
        .filter_map(|file| Some((file.path.clone(), file.text()?.to_owned())))
        .collect();
    let sources = production_sources(&files);
    let of = |language: Language| sources.iter().filter(|s| s.language == language).count();
    let (rust, slint) = (of(Language::Rust), of(Language::Slint));
    assert!(rust > 500, "the scan read {rust} Rust files");
    assert!(slint > 50, "the scan read {slint} Slint files");
    let about: usize = sources.iter().map(|source| findings_in(source).1).sum();
    assert!(about > 100, "{about} statements are about a camera pitch");
    let problems = problems(&sources, ROWS, SITES);
    assert!(
        problems.is_empty(),
        "{} problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}
