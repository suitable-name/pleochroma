//! What the Stone tab must say about the material the scenario puts on the design.

/// The gem facts the Stone tab shows of a material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoneFacts<'a> {
    /// The specific gravity.
    pub sg: &'a str,
    /// The Mohs figure.
    pub mohs: &'a str,
    /// The whole toughness chip.
    pub toughness: &'a str,
    /// The cleavage.
    pub cleavage: &'a str,
}

/// What the app must say about Topaz.
pub const TOPAZ: StoneFacts<'static> = StoneFacts {
    sg: "3.53",
    mohs: "8",
    toughness: "Toughness Poor",
    cleavage: "perfect basal {001}",
};

/// One fact with its wanted and shown text and the label the tab draws for the wanted one.
struct Fact<'a> {
    what: &'static str,
    check: &'static str,
    value_check: &'static str,
    wanted: &'a str,
    shown: &'a str,
    label: String,
}

impl StoneFacts<'_> {
    /// Every fact `shown` has wrong and every label the tab does not draw, as (check, text).
    #[must_use]
    pub fn problems(
        &self,
        shown: &StoneFacts<'_>,
        labels: &[String],
    ) -> Vec<(&'static str, String)> {
        let facts = [
            Fact {
                what: "gem_sg",
                check: "gem-chip-sg",
                value_check: "gem-chip-sg-value",
                wanted: self.sg,
                shown: shown.sg,
                label: format!("Specific gravity {}", self.sg),
            },
            Fact {
                what: "gem_mohs",
                check: "gem-chip-mohs",
                value_check: "gem-chip-mohs-value",
                wanted: self.mohs,
                shown: shown.mohs,
                label: format!("Mohs hardness {}", self.mohs),
            },
            Fact {
                what: "gem_toughness",
                check: "gem-chip-toughness",
                value_check: "gem-chip-toughness-value",
                wanted: self.toughness,
                shown: shown.toughness,
                label: self.toughness.to_owned(),
            },
            Fact {
                what: "gem_cleavage",
                check: "gem-cleavage-line",
                value_check: "gem-cleavage-line-value",
                wanted: self.cleavage,
                shown: shown.cleavage,
                label: format!("Cleavage: {}", self.cleavage),
            },
        ];
        let mut problems = Vec::new();
        for fact in facts {
            if fact.shown != fact.wanted {
                problems.push((
                    fact.value_check,
                    format!(
                        "{} is {:?}, expected {:?}",
                        fact.what, fact.shown, fact.wanted
                    ),
                ));
            }
            if !labels.contains(&fact.label) {
                problems.push((
                    fact.check,
                    format!("the Stone tab does not show {:?}", fact.label),
                ));
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::{StoneFacts, TOPAZ};

    const LABELS: [&str; 4] = [
        "Specific gravity 3.53",
        "Mohs hardness 8",
        "Toughness Poor",
        "Cleavage: perfect basal {001}",
    ];

    fn labels_with(index: usize, text: Option<&str>) -> Vec<String> {
        let mut labels: Vec<String> = LABELS.iter().map(|&label| label.to_owned()).collect();
        match text {
            Some(text) => text.clone_into(&mut labels[index]),
            None => {
                labels.remove(index);
            }
        }
        labels
    }

    fn checks(problems: &[(&'static str, String)]) -> Vec<&'static str> {
        problems.iter().map(|(check, _)| *check).collect()
    }

    #[test]
    fn a_fact_the_tab_leaves_out_is_named() {
        let all = labels_with(0, Some(LABELS[0]));
        assert_eq!(TOPAZ.problems(&TOPAZ, &all), [] as [(&str, String); 0]);

        let stopped = StoneFacts {
            sg: "",
            mohs: "",
            toughness: "",
            cleavage: "",
        };
        let problems = TOPAZ.problems(&stopped, &[]);
        assert_eq!(
            checks(&problems),
            [
                "gem-chip-sg-value",
                "gem-chip-sg",
                "gem-chip-mohs-value",
                "gem-chip-mohs",
                "gem-chip-toughness-value",
                "gem-chip-toughness",
                "gem-cleavage-line-value",
                "gem-cleavage-line",
            ]
        );
        assert_eq!(problems[0].1, "gem_sg is \"\", expected \"3.53\"");

        let heavier = StoneFacts { sg: "3.60", ..TOPAZ };
        assert_eq!(
            TOPAZ.problems(&heavier, &labels_with(0, Some("Specific gravity 3.60"))),
            [
                (
                    "gem-chip-sg-value",
                    "gem_sg is \"3.60\", expected \"3.53\"".to_owned()
                ),
                (
                    "gem-chip-sg",
                    "the Stone tab does not show \"Specific gravity 3.53\"".to_owned()
                ),
            ]
        );
        assert_eq!(
            checks(&TOPAZ.problems(&TOPAZ, &labels_with(2, None))),
            ["gem-chip-toughness"]
        );
        assert_eq!(
            checks(&TOPAZ.problems(&TOPAZ, &labels_with(1, Some("Mohs hardness 8.5")))),
            ["gem-chip-mohs"]
        );
    }
}
