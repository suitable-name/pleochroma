//! The parser of `explore`: every flag, the defaults and every error.

use super::{
    Command, ExploreArgs, MaterialArg, ReportFormat, Topic, parse,
    types::{BUDGET_NAMES, FAMILY_NAMES, budget_word, family_word},
};
use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::explore::{BudgetPreset, ExploreOptions, MoveFamily, Switch};
use std::{collections::BTreeSet, path::PathBuf};

fn argv(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn explore(line: &str) -> ExploreArgs {
    match parse(&argv(line)) {
        Ok(Command::Explore(args)) => args,
        other => panic!("{line:?} should parse as explore: {other:?}"),
    }
}

fn error(line: &str) -> String {
    parse(&argv(line)).expect_err("this line should not parse")
}

#[test]
fn a_bare_explore_line_is_the_standard_run_at_the_default_rating_range() {
    let args = explore("explore a.psdd");
    assert_eq!(args.design, PathBuf::from("a.psdd"));
    assert_eq!(args.material, None);
    assert_eq!(args.budget, BudgetPreset::Standard);
    assert_eq!(args.rate_tilt_deg, 30);
    assert_eq!(args.paths, 8);
    assert_eq!(args.seed, 0);
    assert_eq!(args.options, ExploreOptions::default());
    assert_eq!(args.format, ReportFormat::Text);
    assert_eq!(args.out, None);
    assert_eq!(args.write_designs, None);
    assert!(!args.quiet);
    assert_eq!(args.db, None);
}

#[test]
fn explore_help_is_its_own_page() {
    assert_eq!(
        parse(&argv("explore --help")),
        Ok(Command::Help(Topic::Explore))
    );
    assert_eq!(
        parse(&argv("help explore")),
        Ok(Command::Help(Topic::Explore))
    );
}

#[test]
fn the_run_size_takes_its_three_words_in_any_letter_case() {
    for (word, preset) in BUDGET_NAMES {
        assert_eq!(
            explore(&format!("explore a.psdd --budget {word}")).budget,
            preset
        );
        let upper = word.to_ascii_uppercase();
        assert_eq!(
            explore(&format!("explore a.psdd --budget {upper}")).budget,
            preset
        );
        assert_eq!(budget_word(preset), word);
    }
    let message = error("explore a.psdd --budget huge");
    assert!(message.contains("unknown run size \"huge\""), "{message}");
    assert!(message.contains("quick, standard or thorough"), "{message}");
}

#[test]
fn the_steps_are_one_to_five_and_absent_by_default() {
    assert_eq!(explore("explore a.psdd").steps, None);
    assert_eq!(explore("explore a.psdd --steps 2").steps, Some(2));
    assert_eq!(explore("explore a.psdd --steps 1").steps, Some(1));
    assert_eq!(explore("explore a.psdd --steps 5").steps, Some(5));
    for wrong in ["0", "6", "x", "-1", "2.5"] {
        let message = error(&format!("explore a.psdd --steps {wrong}"));
        assert!(
            message.contains("--steps needs a whole number from 1 to 5"),
            "{message}"
        );
    }
    assert!(error("explore a.psdd --steps").contains("needs a value"));
}

#[test]
fn the_order_of_the_steps_flag_does_not_matter() {
    let first = explore("explore --steps 3 --budget quick a.psdd --paths 2");
    let last = explore("explore a.psdd --paths 2 --budget quick --steps 3");
    assert_eq!(first, last);
    assert_eq!(first.steps, Some(3));
    assert_eq!(first.budget, BudgetPreset::Quick);
}

#[test]
fn the_rating_range_is_30_or_90_and_nothing_else() {
    assert_eq!(explore("explore a.psdd --rate-tilt 30").rate_tilt_deg, 30);
    assert_eq!(explore("explore a.psdd --rate-tilt 90").rate_tilt_deg, 90);
    for wrong in ["45", "0", "-30", "abc", "30.5"] {
        let message = error(&format!("explore a.psdd --rate-tilt {wrong}"));
        assert!(message.contains("--rate-tilt takes 30 or 90"), "{message}");
    }
    assert!(error("explore a.psdd --rate-tilt").contains("needs a value"));
}

#[test]
fn the_path_count_is_one_to_ten() {
    assert_eq!(explore("explore a.psdd --paths 1").paths, 1);
    assert_eq!(explore("explore a.psdd --paths 10").paths, 10);
    for wrong in ["0", "11", "x", "-1", "2.5"] {
        let message = error(&format!("explore a.psdd --paths {wrong}"));
        assert!(
            message.contains("--paths needs a whole number from 1 to 10"),
            "{message}"
        );
    }
}

#[test]
fn the_seed_is_a_whole_number() {
    assert_eq!(explore("explore a.psdd --seed 42").seed, 42);
    assert!(error("explore a.psdd --seed -1").contains("Seed must be a whole number"));
    assert!(error("explore a.psdd --seed 1.5").contains("Seed must be a whole number"));
}

#[test]
fn every_move_type_has_a_word_an_id_and_a_place() {
    assert_eq!(FAMILY_NAMES.len(), MoveFamily::ALL.len());
    for (position, (word, family)) in FAMILY_NAMES.into_iter().enumerate() {
        assert_eq!(family, MoveFamily::ALL[position], "{word}");
        assert_eq!(family_word(family), word);
        let by_word = explore(&format!("explore a.psdd --moves {word}"));
        assert_eq!(by_word.options.families, Some(BTreeSet::from([family])));
        let by_id = explore(&format!("explore a.psdd --moves {}", family.code()));
        assert_eq!(by_id.options.families, Some(BTreeSet::from([family])));
        let lower = explore(&format!(
            "explore a.psdd --moves {}",
            family.code().to_lowercase()
        ));
        assert_eq!(lower.options.families, Some(BTreeSet::from([family])));
    }
}

#[test]
fn a_move_list_has_each_type_once_and_families_is_the_same_flag() {
    let args = explore("explore a.psdd --moves culet,split,table,split");
    assert_eq!(
        args.options.families,
        Some(BTreeSet::from([
            MoveFamily::Culet,
            MoveFamily::Split,
            MoveFamily::Table
        ]))
    );
    let mixed = explore("explore a.psdd --families M3,break-facets,TURN,");
    assert_eq!(
        mixed.options.families,
        Some(BTreeSet::from([
            MoveFamily::Table,
            MoveFamily::BreakFacets,
            MoveFamily::Turn
        ]))
    );
}

#[test]
fn a_move_list_names_its_mistakes() {
    let unknown = error("explore a.psdd --moves culet,sideways");
    assert!(
        unknown.contains("unknown move type \"sideways\""),
        "{unknown}"
    );
    for (word, _) in FAMILY_NAMES {
        assert!(unknown.contains(word), "{unknown}");
    }
    assert!(error("explore a.psdd --moves ,").contains("at least one move type"));
    assert!(error("explore a.psdd --moves culet --families split").contains("give --moves once"));
    assert!(error("explore a.psdd --moves").contains("needs a value"));
}

#[test]
fn the_block_is_the_pavilion_or_the_crown() {
    assert_eq!(
        explore("explore a.psdd --block pavilion").options.block,
        Some(Block::Pavilion)
    );
    assert_eq!(
        explore("explore a.psdd --block Crown").options.block,
        Some(Block::Crown)
    );
    assert_eq!(explore("explore a.psdd").options.block, None);
    let message = error("explore a.psdd --block girdle");
    assert!(message.contains("expected pavilion or crown"), "{message}");
}

#[test]
fn each_switch_takes_yes_or_no() {
    let all_on = ExploreOptions::default();
    assert!(
        all_on.switches.is_on(Switch::KeepOutline)
            && all_on.switches.is_on(Switch::KeepMeetPoints)
            && all_on.switches.is_on(Switch::AddFacets)
    );
    let off = explore(
        "explore a.psdd --keep-outline no --keep-meets no --add-facets no \
         --remove-merge no --table-crown no",
    )
    .options;
    assert!(!off.switches.is_on(Switch::KeepOutline));
    assert!(!off.switches.is_on(Switch::KeepMeetPoints));
    assert!(!off.switches.is_on(Switch::AddFacets));
    assert!(!off.switches.is_on(Switch::RemoveOrMerge));
    assert!(!off.switches.is_on(Switch::ChangeTableAndCrown));
    let on = explore(
        "explore a.psdd --keep-outline yes --keep-meets YES --add-facets on \
         --remove-merge yes --table-crown yes",
    )
    .options;
    assert_eq!(on, ExploreOptions::default());
    for flag in [
        "--keep-outline",
        "--keep-meets",
        "--add-facets",
        "--remove-merge",
        "--table-crown",
    ] {
        let message = error(&format!("explore a.psdd {flag} maybe"));
        assert!(
            message.contains(&format!("{flag} takes yes or no")),
            "{message}"
        );
        assert!(error(&format!("explore a.psdd {flag}")).contains("needs a value"));
    }
}

#[test]
fn the_report_is_text_json_or_csv() {
    assert_eq!(explore("explore a.psdd --json").format, ReportFormat::Json);
    assert_eq!(explore("explore a.psdd --csv").format, ReportFormat::Csv);
    assert_eq!(
        error("explore a.psdd --json --csv"),
        "give one of --json and --csv, not both"
    );
}

#[test]
fn the_files_the_run_writes_and_its_quiet_flag() {
    let args =
        explore("explore a.psdd --out report.txt --write-designs paths --quiet --db lib.sqlite");
    assert_eq!(args.out, Some(PathBuf::from("report.txt")));
    assert_eq!(args.write_designs, Some(PathBuf::from("paths")));
    assert!(args.quiet);
    assert_eq!(args.db, Some(PathBuf::from("lib.sqlite")));
    assert!(error("explore a.psdd --write-designs").contains("needs a value"));
}

#[test]
fn the_material_is_a_name_or_an_index_but_not_both() {
    assert_eq!(
        explore("explore a.psdd --material Sapphire").material,
        Some(MaterialArg::Named("Sapphire".to_string()))
    );
    assert_eq!(
        explore("explore a.psdd --ri 1.76").material,
        Some(MaterialArg::Ri(1.76))
    );
    assert!(error("explore a.psdd --material Sapphire --ri 1.76").contains("give one of"));
    assert!(error("explore a.psdd --ri 0.5").contains("--ri needs a refractive index"));
}

#[test]
fn explore_takes_exactly_one_design() {
    assert!(error("explore").contains("needs a design file"));
    assert!(error("explore --json").contains("needs a design file"));
    let message = error("explore a.psdd b.psdd");
    assert!(
        message.contains("takes one design file, got 2"),
        "{message}"
    );
}

#[test]
fn explore_takes_no_lighting_and_no_tilt_range() {
    for line in [
        "explore a.psdd --lighting daylight",
        "explore a.psdd --tilt-range 30",
        "explore a.psdd --out-dir out",
        "explore a.psdd --frobnicate",
    ] {
        let message = error(line);
        assert!(message.contains("unknown flag"), "{line}: {message}");
        assert!(message.contains("\"explore\""), "{line}: {message}");
    }
}

#[test]
fn flags_may_come_before_the_design() {
    let args = explore("explore --budget quick --rate-tilt 90 a.psdd --paths 3");
    assert_eq!(args.design, PathBuf::from("a.psdd"));
    assert_eq!(args.budget, BudgetPreset::Quick);
    assert_eq!(args.rate_tilt_deg, 90);
    assert_eq!(args.paths, 3);
}

#[test]
fn the_explore_command_names_its_design_and_the_unknown_command_list_names_it() {
    let command = parse(&argv("explore a.psdd")).expect("parses");
    assert_eq!(command.design(), Some(std::path::Path::new("a.psdd")));
    let message = error("frobnicate a.psdd");
    assert!(message.contains("optimize, explore, retarget"), "{message}");
}
