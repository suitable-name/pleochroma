//! What one round of Tab or Shift+Tab through a dialog must show.

/// One text field of the window at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The name of the field.
    pub label: String,
    /// The text it holds.
    pub value: String,
    /// Whether it lies in the dialog.
    pub inside: bool,
}

/// Where one press brought the keyboard, and all fields before and after a digit was typed there.
///
/// Both lists are empty when no field had the keyboard.
#[derive(Clone, Debug)]
pub struct Stop {
    /// The types of the focused item and its ancestors, innermost first.
    pub path: Vec<String>,
    /// The fields before the digit.
    pub before: Vec<Field>,
    /// The fields after the digit.
    pub after: Vec<Field>,
}

/// One round through a dialog.
#[derive(Clone, Debug)]
pub struct Walk {
    /// One entry for each press.
    pub stops: Vec<Stop>,
    /// Whether the dialog itself had the keyboard again at the end.
    pub came_home: bool,
}

/// The findings of one round with `key` through the dialog `component`, whose fields are
/// `fields`: check and text.
#[must_use]
pub fn walk_problems(
    component: &str,
    key: &str,
    fields: &[String],
    walk: &Walk,
) -> Vec<(&'static str, String)> {
    if fields.len() < 2 {
        return vec![(
            "tab-form-has-fields",
            format!(
                "{component} shows {} text field(s), at least two are expected",
                fields.len()
            ),
        )];
    }
    let mut found = Vec::new();
    let left = walk
        .stops
        .iter()
        .find(|stop| !stop.path.iter().any(|name| *name == component));
    if let Some(stop) = left {
        let to = stop.path.first().map_or("nothing", String::as_str);
        found.push((
            "tab-stays-in-dialog",
            format!("{key} left {component} for {to}"),
        ));
    }
    let mut reached: Vec<&str> = Vec::new();
    for stop in &walk.stops {
        if stop.before.len() != stop.after.len() {
            found.push((
                "tab-field-list-changed",
                format!(
                    "typing changed the number of fields from {} to {}",
                    stop.before.len(),
                    stop.after.len()
                ),
            ));
            continue;
        }
        for (was, now) in stop.before.iter().zip(&stop.after) {
            if was.value == now.value {
                continue;
            }
            if now.inside {
                reached.push(now.label.as_str());
            } else {
                found.push((
                    "tab-types-outside",
                    format!(
                        "a digit typed after {key} went into {:?}, outside {component}",
                        now.label
                    ),
                ));
            }
        }
    }
    if left.is_some() {
        return found;
    }
    let missing: Vec<&String> = fields
        .iter()
        .filter(|field| !reached.contains(&field.as_str()))
        .collect();
    if !missing.is_empty() {
        found.push((
            "tab-reaches-every-field",
            format!("{key} never reached {missing:?} in {component}"),
        ));
    }
    if !walk.came_home {
        found.push((
            "tab-round-ends",
            format!(
                "{key} did not come back to {component} after {} presses",
                walk.stops.len()
            ),
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{Field, Stop, Walk, walk_problems};

    fn field(label: &str, value: &str, inside: bool) -> Field {
        Field {
            label: label.to_owned(),
            value: value.to_owned(),
            inside,
        }
    }

    fn list(width: &str, depth: &str, search: &str) -> Vec<Field> {
        vec![
            field("Search the Library", search, false),
            field("Width", width, true),
            field("Depth", depth, true),
        ]
    }

    fn path(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    fn stop(names: &[&str], before: Vec<Field>, after: Vec<Field>) -> Stop {
        Stop {
            path: path(names),
            before,
            after,
        }
    }

    /// The findings of a round over `stops` through a dialog with `fields`.
    fn run(fields: &[&str], stops: Vec<Stop>, came_home: bool) -> Vec<(&'static str, String)> {
        let walk = Walk { stops, came_home };
        walk_problems("NewDesignDialog", "Tab", &path(fields), &walk)
    }

    fn one(check: &'static str, text: &str) -> Vec<(&'static str, String)> {
        vec![(check, text.to_owned())]
    }

    #[test]
    fn a_round_that_leaks_or_misses_a_field_is_named() {
        const FIELDS: &[&str] = &["Width", "Depth"];
        const INSIDE: &[&str] = &["LineEdit", "NewDesignDialog"];
        let card = stop(&["TemplateCard", "NewDesignDialog"], Vec::new(), Vec::new());
        let width = stop(INSIDE, list("1", "2", ""), list("17", "2", ""));
        let depth = stop(INSIDE, list("17", "2", ""), list("17", "27", ""));
        let search = stop(
            &["LineEdit", "HeaderToolbar"],
            list("1", "2", ""),
            list("1", "2", "7"),
        );
        let dead = stop(INSIDE, list("1", "2", ""), list("1", "2", ""));
        let nobody = stop(&[], Vec::new(), Vec::new());
        let shorter = stop(
            INSIDE,
            list("1", "2", ""),
            list("1", "2", "").into_iter().take(2).collect(),
        );

        let right = vec![card.clone(), width.clone(), depth.clone()];
        assert_eq!(run(FIELDS, right.clone(), true), [] as [(&str, String); 0]);
        assert_eq!(
            run(FIELDS, vec![card.clone(), search], false),
            [
                (
                    "tab-stays-in-dialog",
                    "Tab left NewDesignDialog for LineEdit".to_owned()
                ),
                (
                    "tab-types-outside",
                    "a digit typed after Tab went into \"Search the Library\", outside \
                     NewDesignDialog"
                        .to_owned()
                ),
            ]
        );
        assert_eq!(
            run(FIELDS, vec![nobody], false),
            one("tab-stays-in-dialog", "Tab left NewDesignDialog for nothing")
        );
        assert_eq!(
            run(FIELDS, vec![card, width.clone(), dead], true),
            one(
                "tab-reaches-every-field",
                "Tab never reached [\"Depth\"] in NewDesignDialog"
            )
        );
        assert_eq!(
            run(FIELDS, right, false),
            one(
                "tab-round-ends",
                "Tab did not come back to NewDesignDialog after 3 presses"
            )
        );
        assert_eq!(
            run(FIELDS, vec![shorter, width.clone(), depth], true),
            one(
                "tab-field-list-changed",
                "typing changed the number of fields from 3 to 2"
            )
        );
        assert_eq!(
            run(&["Width"], vec![width], true),
            one(
                "tab-form-has-fields",
                "NewDesignDialog shows 1 text field(s), at least two are expected"
            )
        );
        assert_eq!(
            run(&[], Vec::new(), true),
            one(
                "tab-form-has-fields",
                "NewDesignDialog shows 0 text field(s), at least two are expected"
            )
        );
    }
}
