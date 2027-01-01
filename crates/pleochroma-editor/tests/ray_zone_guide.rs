//! Color-zone and Ray-Traced coverage in the lessons as the editor serves them.

use pleochroma_editor::guide::{
    Guide, GuideCatalog, GuideStep, WebLibrary, screen_text, static_guides,
};

const COLOR_PATTERN: &str = "viewing-color-pattern";
const AMETRINE: &str = "viewing-ametrine";
const SOLID: &str = "viewing-solid-picking";
const PATH: &str = "path traced";
const RAY: &str = "ray traced";
const ENGINE_PAIRS: &[&str] = &[
    "path traced and ray traced",
    "ray traced and path traced",
    "path traced as well as ray traced",
    "ray traced as well as path traced",
];
const ZONES: &[&str] = &[
    "zone",
    "zones",
    "zoning",
    "color zone",
    "color zones",
    "color bands",
    "colored regions",
];
const DISPLAYS: &[&str] = &[
    "show", "shows", "display", "displays", "render", "renders", "visible", "appear", "appears",
    "reveal", "reveals",
];
const OMITS: &[&str] = &[
    "leave out",
    "leaves out",
    "left out",
    "omit",
    "omits",
    "omitted",
    "skip",
    "skips",
    "exclude",
    "excludes",
    "lack",
    "lacks",
    "without",
    "do not",
    "does not",
    "can not",
    "cannot",
    "don t",
    "doesn t",
    "can t",
    "never",
    "no",
    "ignores",
    "discards",
    "flattens",
];
const RAY_OMISSIONS: &[&str] = &[
    "polarization",
    "doubling",
    "haze",
    "edge rounding",
    "rounded edges",
];
const RAY_ALIASES: &[&str] = &["it", "the tracer", "this mode"];
const BASE_ONLY: &[&str] = &[
    "base color only",
    "only the base color",
    "only a base color",
    "only base color",
    "only the underlying color",
    "only a single color",
    "only one color",
    "a flat color",
    "a single uniform color",
    "the base color alone",
];

fn normalize(text: &str) -> String {
    screen_text(text)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn has(text: &str, phrase: &str) -> bool {
    text.match_indices(phrase).any(|(start, _)| {
        let end = start + phrase.len();
        (start == 0 || text.as_bytes()[start - 1] == b' ')
            && (end == text.len() || text.as_bytes()[end] == b' ')
    })
}

fn has_any(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| has(text, phrase))
}

fn clauses(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(['.', ';', '!', '?', '\n']).map(normalize)
}

fn step_text(step: &GuideStep) -> impl Iterator<Item = &str> {
    [
        step.title.as_str(),
        &step.intro,
        &step.check,
        &step.why,
        &step.waiting,
    ]
    .into_iter()
    .chain(step.actions.iter().map(String::as_str))
}

fn contradicts_zones(clause: &str, ray_step: bool) -> bool {
    if let Some((before, after)) = clause.split_once(" but ") {
        return contradicts_zones(before, ray_step)
            || contradicts_zones(after, ray_step || has(before, RAY));
    }
    let names_ray = has(clause, RAY);
    let ray_subject = names_ray
        || ray_step
            && RAY_ALIASES
                .iter()
                .any(|subject| after_prefix(clause, subject).is_some());
    let asserts_base_only = ray_subject
        && (has_any(clause, BASE_ONLY) || has(clause, "ray traced show the base color"));
    let denies_zones = has_any(clause, ZONES)
        && has_any(clause, OMITS)
        && (names_ray || has(clause, PATH) || ray_step && !has(clause, "solid"));
    let limits_zones_to_path = has_any(clause, ZONES)
        && has_any(
            clause,
            &["only path traced", "path traced alone", "path traced only"],
        )
        && !has_any(clause, ENGINE_PAIRS);
    let historical_list = has(clause, "haze zoning and edge rounding");
    asserts_base_only || denies_zones || limits_zones_to_path || historical_list
}

fn after_prefix<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let tail = text.strip_prefix(phrase)?;
    if tail.is_empty() {
        Some(tail)
    } else {
        tail.strip_prefix(' ')
    }
}

fn skip_words<'a>(mut text: &'a str, words: &[&str]) -> &'a str {
    while let Some((word, rest)) = text.split_once(' ') {
        if !words.contains(&word) {
            break;
        }
        text = rest;
    }
    if words.contains(&text) { "" } else { text }
}

fn names_zones(text: &str) -> bool {
    let text = skip_words(text, &["the", "all", "both", "each", "of", "its"]);
    ZONES.iter().any(|zone| after_prefix(text, zone).is_some())
}

fn zones_are_visible(clause: &str) -> bool {
    ZONES.iter().any(|&zone| {
        clause.match_indices(zone).any(|(start, _)| {
            if start != 0 && clause.as_bytes()[start - 1] != b' ' {
                return false;
            }
            let Some(tail) = after_prefix(&clause[start..], zone) else {
                return false;
            };
            let tail = skip_words(tail, &["also", "are", "is", "can", "be", "still"]);
            DISPLAYS
                .iter()
                .any(|verb| after_prefix(tail, verb).is_some())
        })
    })
}

fn shows_zones(clause: &str, engine: &str) -> bool {
    if !has(clause, engine) || contradicts_zones(clause, has(clause, RAY)) {
        return false;
    }
    let Some((before, after)) = clause.split_once(engine) else {
        return false;
    };
    let after = skip_words(
        after.trim_start(),
        &[
            "view", "views", "mode", "modes", "both", "each", "can", "will", "also",
        ],
    );
    let displays_zones = DISPLAYS
        .iter()
        .any(|verb| after_prefix(after, verb).is_some_and(names_zones));
    let zones_show_in_engine = [" in both the ", " in both ", " in the ", " in ", " with "]
        .iter()
        .any(|&suffix| before.strip_suffix(suffix).is_some_and(zones_are_visible));
    let engine_leads_the_claim = ["in ", "in the ", "in both ", "in both the "].contains(&before)
        && names_zones(after)
        && zones_are_visible(after);
    displays_zones || zones_show_in_engine || engine_leads_the_claim
}

fn both_engines(clause: &str) -> bool {
    ENGINE_PAIRS.iter().any(|pair| shows_zones(clause, pair))
}

fn ray_shows_zones(clause: &str) -> bool {
    shows_zones(clause, RAY)
}

fn ray_omissions(clause: &str) -> bool {
    let scope = clause.split(" but ").next().unwrap_or(clause);
    if has_any(
        scope,
        &["does not omit", "does not leave out", "never omits"],
    ) {
        return false;
    }
    let Some((_, omitted)) = OMITS.iter().find_map(|&phrase| {
        has(scope, phrase)
            .then(|| scope.split_once(phrase))
            .flatten()
    }) else {
        return false;
    };
    has(omitted, "polarization")
        && has(omitted, "doubling")
        && has(omitted, "haze")
        && has_any(omitted, &["edge rounding", "rounded edges"])
        && !has_any(omitted, ZONES)
}

fn claims_ray_shows_an_omission(clause: &str, ray_step: bool) -> bool {
    if let Some((before, after)) = clause.split_once(" but ") {
        return claims_ray_shows_an_omission(before, ray_step)
            || claims_ray_shows_an_omission(after, ray_step);
    }
    let subject = after_prefix(clause, RAY).or_else(|| {
        ray_step
            .then(|| {
                RAY_ALIASES
                    .iter()
                    .find_map(|subject| after_prefix(clause, subject))
            })
            .flatten()
    });
    let Some(tail) = subject else {
        return false;
    };
    let tail = skip_words(tail, &["view", "mode", "also", "can", "still"]);
    let verbs = DISPLAYS.iter().chain(&["includes", "supports"]);
    for verb in verbs {
        if let Some(object) = after_prefix(tail, verb) {
            let object = skip_words(object, &["the", "all", "both", "even"]);
            if RAY_OMISSIONS
                .iter()
                .any(|feature| after_prefix(object, feature).is_some())
            {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Problem {
    MissingLesson,
    Contradiction,
    MissingCombinedClaim,
    MissingRayClaim,
    MissingOmissions,
    MissingWebControls,
}

fn lesson<'a>(guides: &'a [Guide], id: &str) -> Result<&'a Guide, Problem> {
    guides
        .iter()
        .find(|guide| guide.id == id)
        .ok_or(Problem::MissingLesson)
}

fn about_ray(step: &GuideStep) -> bool {
    [&step.title, &step.intro]
        .into_iter()
        .any(|text| has(&normalize(text), RAY))
}

fn web_render_control(step: &GuideStep, engine: &str) -> bool {
    step.actions
        .iter()
        .map(|action| normalize(action))
        .any(|action| {
            has(&action, engine) && has(&action, "render tab") && has(&action, "render settings")
        })
}

fn ametrine_view(step: &GuideStep) -> bool {
    clauses(&step.intro).any(|clause| zones_are_visible(&clause))
        && step
            .actions
            .iter()
            .any(|action| has(&normalize(action), PATH))
        && clauses(&step.why).any(|clause| ray_shows_zones(&clause))
}

fn check(guide: &Guide, web: bool) -> Result<(), Problem> {
    if [&guide.title, &guide.summary]
        .into_iter()
        .flat_map(|text| clauses(text))
        .any(|clause| contradicts_zones(&clause, false))
        || guide.steps.iter().any(|step| {
            let ray_step = step_text(step).any(|line| has(&normalize(line), RAY));
            step_text(step).flat_map(clauses).any(|clause| {
                contradicts_zones(&clause, ray_step)
                    || guide.id == SOLID && claims_ray_shows_an_omission(&clause, ray_step)
            })
        })
    {
        return Err(Problem::Contradiction);
    }

    match guide.id.as_str() {
        COLOR_PATTERN => {
            if !guide.steps.iter().any(|step| {
                step_text(step)
                    .flat_map(clauses)
                    .any(|clause| both_engines(&clause))
            }) {
                return Err(Problem::MissingCombinedClaim);
            }
            if !guide
                .steps
                .iter()
                .any(|step| clauses(&step.why).any(|clause| ray_shows_zones(&clause)))
            {
                return Err(Problem::MissingRayClaim);
            }
        }
        AMETRINE => {
            let Some(view) = guide.steps.iter().find(|step| ametrine_view(step)) else {
                return Err(Problem::MissingRayClaim);
            };
            if web && !web_render_control(view, PATH) {
                return Err(Problem::MissingWebControls);
            }
        }
        SOLID => {
            let Some(view) = guide
                .steps
                .iter()
                .filter(|step| about_ray(step))
                .find(|step| {
                    step_text(step)
                        .flat_map(clauses)
                        .any(|clause| ray_omissions(&clause))
                })
            else {
                return Err(Problem::MissingOmissions);
            };
            if web && !web_render_control(view, RAY) {
                return Err(Problem::MissingWebControls);
            }
        }
        _ => return Err(Problem::MissingLesson),
    }
    Ok(())
}

#[test]
fn the_viewing_lessons_state_the_ray_zone_facts() {
    let desktop = static_guides();
    for id in [COLOR_PATTERN, AMETRINE, SOLID] {
        assert_eq!(
            lesson(&desktop, id).and_then(|guide| check(guide, false)),
            Ok(()),
            "{id}"
        );
    }
    let browser = GuideCatalog::new();
    for id in [AMETRINE, SOLID] {
        let served = browser
            .web_guide(id, WebLibrary::Unavailable)
            .ok_or(Problem::MissingLesson);
        assert_eq!(
            served.and_then(|guide| check(&guide, true)),
            Ok(()),
            "web {id}"
        );
    }
}

#[test]
fn ray_zone_facts_accept_paraphrases() {
    let desktop = static_guides();
    let mut pattern = lesson(&desktop, COLOR_PATTERN)
        .expect("color-pattern lesson")
        .clone();
    let combined = "Both ray–traced and PATH-TRACED render the colored regions!";
    let ray = "Ray-Traced reveals the color bands as well.";
    assert!(both_engines(&normalize(combined)));
    assert!(ray_shows_zones(&normalize(ray)));
    pattern.steps[0].actions = vec![combined.to_owned()];
    pattern.steps[3].why = ray.to_owned();
    assert_eq!(check(&pattern, false), Ok(()));

    let mut solid = lesson(&desktop, SOLID).expect("solid lesson").clone();
    let view = solid
        .steps
        .iter_mut()
        .find(|step| about_ray(step))
        .expect("Ray-Traced step");
    let omitted = "This mode omits haze, rounded edges, doubling, and polarization.";
    assert!(ray_omissions(&normalize(omitted)));
    view.why = omitted.to_owned();
    assert_eq!(check(&solid, false), Ok(()));
}

#[test]
fn missing_claims_fail_with_correct_text_in_another_lesson() {
    let mut desktop = static_guides();
    let pattern = desktop
        .iter_mut()
        .find(|guide| guide.id == COLOR_PATTERN)
        .expect("pattern lesson");
    for wording in [
        "Path-Traced and Ray-Traced render the stone. The pattern shows the zones.",
        "Path-Traced and Ray-Traced render the stone, and a pattern shows the zones.",
    ] {
        pattern.steps[0].actions = vec![wording.to_owned()];
        assert_eq!(check(pattern, false), Err(Problem::MissingCombinedClaim));
    }
    assert_eq!(
        lesson(&desktop, AMETRINE).and_then(|guide| check(guide, false)),
        Ok(())
    );
    assert!(matches!(
        lesson(&desktop, "missing-viewing-lesson"),
        Err(Problem::MissingLesson)
    ));
}

#[test]
fn incorrect_overlay_claims_fail_even_with_correct_desktop_text() {
    let catalog = GuideCatalog::new();
    let served = catalog
        .web_guide(AMETRINE, WebLibrary::Unavailable)
        .expect("adapted Ametrine lesson");
    assert_eq!(
        check(catalog.get(AMETRINE).expect("desktop Ametrine"), false),
        Ok(())
    );
    assert_eq!(
        check(catalog.get(AMETRINE).expect("desktop Ametrine"), true),
        Err(Problem::MissingWebControls)
    );

    let mut missing = served.clone();
    let view = missing
        .steps
        .iter_mut()
        .find(|step| ametrine_view(step))
        .expect("adapted viewing step");
    view.why = "Ray-Traced is a fast preview. The pattern has color zones.".to_owned();
    assert_eq!(check(&missing, true), Err(Problem::MissingRayClaim));

    for wording in [
        "PATH-TRACED and RAY-TRACED show the base color.",
        "RAY-TRACED shows only the base color.",
        "PATH-TRACED and RAY-TRACED show a base color only.",
        "Ray-Traced leaves out haze, zoning and edge rounding.",
        "Ray–Traced cannot display the colored regions.",
        "Only Path-Traced reveals the color bands.",
        "It skips color zones.",
        "It shows only the base color.",
    ] {
        let mut wrong = served.clone();
        let view = wrong
            .steps
            .iter_mut()
            .find(|step| ametrine_view(step))
            .expect("adapted viewing step");
        view.waiting = wording.to_owned();
        assert_eq!(
            check(&wrong, true),
            Err(Problem::Contradiction),
            "{wording}"
        );
    }
}

#[test]
fn missing_or_incorrect_omissions_fail_the_solid_lesson() {
    let desktop = static_guides();
    let mut solid = lesson(&desktop, SOLID).expect("solid lesson").clone();
    let view = solid
        .steps
        .iter_mut()
        .find(|step| about_ray(step))
        .expect("Ray-Traced step");
    view.why = "It leaves out polarization, doubling and edge rounding.".to_owned();
    assert_eq!(check(&solid, false), Err(Problem::MissingOmissions));

    let view = solid
        .steps
        .iter_mut()
        .find(|step| about_ray(step))
        .expect("Ray-Traced step");
    view.why = "It skips color zones as well as polarization, doubling, haze and edge rounding."
        .to_owned();
    assert_eq!(check(&solid, false), Err(Problem::Contradiction));
}

#[test]
fn a_contradictory_ray_traced_claim_fails_even_alongside_the_correct_omission_list() {
    let desktop = static_guides();
    let mut solid = lesson(&desktop, SOLID).expect("solid lesson").clone();
    let view = solid
        .steps
        .iter_mut()
        .find(|step| about_ray(step))
        .expect("Ray-Traced step");
    view.check.push_str(" It shows haze.");
    assert_eq!(check(&solid, false), Err(Problem::Contradiction));
}
