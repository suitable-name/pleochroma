use super::*;

#[test]
fn census_takes_sources_targets_modes_and_output_flags() {
    let Command::Census(args) = parsed(
        "census a.asc --templates --fixtures --db lib.sqlite --all --limit 5 --offset 2 \
         --targets sapphire,cz,1.7 --modes optimize,shift --crown fraction=0.33 --budget 50 \
         --timings --out c.csv --out-dir stones --json",
    ) else {
        panic!("expected census");
    };
    assert_eq!(args.files, vec![PathBuf::from("a.asc")]);
    assert!(args.builtins.templates && args.builtins.fixtures && args.all);
    assert!(args.output.timings && args.output.json);
    assert_eq!(args.db, Some(PathBuf::from("lib.sqlite")));
    assert_eq!((args.limit, args.offset, args.budget), (Some(5), 2, 50));
    assert_eq!(
        args.targets,
        vec![
            MaterialArg::Named("sapphire".to_string()),
            MaterialArg::Named("Cubic Zirconia".to_string()),
            MaterialArg::Ri(1.7),
        ]
    );
    assert_eq!(args.modes, vec![Mode::Shift, Mode::Optimize]);
    assert_eq!(
        args.crown,
        CrownShift {
            fraction: 0.33,
            scale_by_ratio: false,
            follow_pavilion: false
        }
    );
    assert_eq!(args.out, Some(PathBuf::from("c.csv")));
    assert_eq!(args.out_dir, Some(PathBuf::from("stones")));
}

#[test]
fn census_defaults_are_the_five_materials_in_shift_mode() {
    let Command::Census(args) = parsed("census --templates") else {
        panic!("expected census");
    };
    assert_eq!(args.targets.len(), 5);
    assert_eq!(args.modes, vec![Mode::Shift]);
    assert_eq!(args.crown, CrownShift::default());
    assert_eq!(args.budget, 100);
    assert_eq!(args.identify_ppm, None);
    assert_eq!(args.shift_part, None);
    assert_eq!(parsed("census --help"), Command::Help(Topic::Census));
}

#[test]
fn census_takes_a_part_of_the_shift_change_for_both_modes() {
    let Command::Census(args) =
        parsed("census --templates --shift-part 0.5 --modes shift,optimize")
    else {
        panic!("expected census");
    };
    assert_eq!(args.shift_part, Some(0.5));
    assert_eq!(args.modes, vec![Mode::Shift, Mode::Optimize]);
    // 1 is the whole change of the critical angle.
    let Command::Census(whole) = parsed("census --templates --shift-part 1") else {
        panic!("expected census");
    };
    assert_eq!(whole.shift_part, Some(1.0));
    for refused in ["0", "1.5", "-0.25"] {
        assert!(
            error(&format!("census --templates --shift-part {refused}"))
                .contains("more than 0 and at most 1"),
            "{refused}"
        );
    }
    assert!(error("census --templates --shift-part half").contains("needs a number"));
}

#[test]
fn census_takes_an_identification_radius_for_the_shift_mode_only() {
    let Command::Census(args) = parsed("census --templates --identify-ppm 1000") else {
        panic!("expected census");
    };
    assert_eq!(args.identify_ppm, Some(1000.0));
    assert!(error("census --templates --identify-ppm 5").contains("between 10 and 5000"));
    assert!(error("census --templates --identify-ppm wide").contains("needs a number"));
    assert!(
        error("census --templates --identify-ppm 300 --modes shift,optimize")
            .contains("shift mode")
    );
}

#[test]
fn census_refuses_a_line_without_designs_or_with_a_library_misuse() {
    assert!(error("census").contains("needs designs to measure"));
    assert!(error("census --all").contains("give --db FILE"));
    assert!(error("census --db lib.sqlite").contains("--all or --ids"));
    assert!(error("census --db l.sqlite --all --ids 1,2").contains("not both"));
    assert!(error("census --templates --crown sideways").contains("--crown needs"));
    assert!(error("census --templates --modes fast").contains("unknown mode"));
    assert!(error("census --templates --ids x").contains("whole numbers"));
}
