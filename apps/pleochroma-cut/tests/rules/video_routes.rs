//! Rules for the filmed routes of the tutorial videos, which no unit test can run.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, flat};

use crate::{
    hits,
    settle::{body, spoken_body},
};

mod duplicates;
mod housekeeping;
mod lessons;
mod new_design;

/// The source of a file of the video harness, `file` relative to `tests/tutorial_videos/`.
fn film(file: &str) -> SourceText {
    source(&format!("tests/tutorial_videos/{file}"))
}

/// The code of the function `item` of the video harness file `file`.
fn film_body(file: &str, item: &str) -> String {
    body(&film(file), item).unwrap_or_else(|| panic!("{file} has no {item}"))
}

/// Whether the row's menu is asked for before the palette is.
fn menu_before_palette(body: &str) -> bool {
    match (
        body.find("row_menu_label()"),
        body.find("film_palette_command("),
    ) {
        (Some(menu), Some(palette)) => menu < palette,
        _ => false,
    }
}

#[test]
fn the_videos_ask_the_table_of_reading_steps_first() {
    let dispatch = flat(&film_body("scripts.rs", "fn explicit_script("));
    let asked = dispatch
        .find("self.film_reading_step(n)?")
        .expect("the table is asked");
    let module = dispatch
        .find("optical_routes::drive(")
        .expect("the modules are asked");
    assert!(asked < module, "{dispatch}");

    let worked = film_body("scripts.rs", "fn film_reading_step(");
    for form in ["look_note(", "note_once("] {
        assert!(worked.contains(form), "{form}: {worked}");
    }

    let comments = comment_runs(&film("scripts/render_effect_routes.rs"));
    assert!(
        !comments.iter().any(|run| run.contains("Not filmed:")),
        "{comments:#?}"
    );

    let drive = source("tests/ui_harness/scenarios/tutorials/drive.rs");
    let step = body(&drive, "fn drive_step(").expect("the driver has its step");
    let run = step.find("run_reading(").expect("the route is run");
    let next = step.find("press_next(ctx").expect("Next is pressed");
    assert!(run < next, "{step}");
}

/// The calls of `.gesture(` in the code `body`, each with its third argument.
fn gesture_holds(body: &str) -> Vec<String> {
    let code = flat(body);
    code.split(".gesture(")
        .skip(1)
        .map(|call| {
            let mut depth = 0_usize;
            let mut arguments = vec![String::new()];
            for c in call.chars() {
                match c {
                    '(' => depth += 1,
                    ')' if depth == 0 => break,
                    ')' => depth -= 1,
                    ',' if depth == 0 => {
                        arguments.push(String::new());
                        continue;
                    }
                    _ => {}
                }
                if let Some(argument) = arguments.last_mut() {
                    argument.push(c);
                }
            }
            arguments
                .get(2)
                .map_or_else(String::new, |argument| argument.trim().to_owned())
        })
        .collect()
}

/// The place of each of `forms` in `code`; each must be there.
fn places(code: &str, forms: &[&str]) -> Vec<usize> {
    forms
        .iter()
        .map(|form| code.find(form).unwrap_or_else(|| panic!("no {form}: {code}")))
        .collect()
}

#[test]
fn a_held_key_goes_through_the_operator() {
    assert_eq!(gesture_holds("a.gesture(s, (e.0, e.1), None)?;"), ["None"]);

    let actions = "scripts/actions.rs";
    let gesture = flat(&film_body(actions, "fn gesture("));
    let found = places(
        &gesture,
        &[
            "Operator::hold(self, None, key, true)",
            "drag_along(",
            "Operator::hold(self, None, key, false)",
            "dragged?",
        ],
    );
    assert!(found.is_sorted(), "{gesture}");
    let code = flat(&film(actions).code());
    let signature = code
        .split_once("fn gesture(")
        .and_then(|(_, rest)| rest.split_once('{'))
        .map(|(signature, _)| signature)
        .expect("the signature of the drag");
    assert!(!signature.contains("bool"), "{signature}");

    let mut shifted = Vec::new();
    let mut calls = 0;
    for file in sources("tests/tutorial_videos", "rs") {
        for held in gesture_holds(&file.code()) {
            calls += 1;
            match held.as_str() {
                "None" => {}
                "Some(HeldKey::Shift)" => shifted.push(file.path().to_owned()),
                other => panic!("{}: a drag holds {other}", file.path()),
            }
        }
    }
    assert_eq!(calls, 5);
    assert_eq!(shifted.len(), 1, "{shifted:?}");
    assert!(shifted[0].ends_with("manual_view_routes.rs"), "{shifted:?}");

    let wheel = film_body("scripts/table_routes.rs", "fn nudge_angle_with_wheel(");
    let found = places(
        &wheel,
        &[
            "HeldKey::Control, true)",
            "show_keys(",
            "PointerScrolled",
            "HeldKey::Control, false)",
        ],
    );
    assert!(found.is_sorted(), "{wheel}");
    assert!(film_body("operator.rs", "fn hold(").contains("show_keys("));
}

#[test]
fn no_video_route_presses_at_a_fixed_place() {
    for file in sources("tests/tutorial_videos", "rs") {
        let gone = hits(
            "video_clear-area",
            &file,
            &[
                "fn covers(",
                "fn wholly_inside(",
                "fn viewport_obstructions(",
                "fn overlay_spots(",
            ],
        );
        assert_eq!(gone.len(), 0, "{}", file.path());
    }

    for (file, drags) in [
        ("scripts/optical_routes.rs", 1),
        ("scripts/manual_view_routes.rs", 2),
        ("scripts/welcome_routes.rs", 1),
    ] {
        let code = film(file).code();
        assert_eq!(code.matches(".gesture(").count(), drags, "{file}");
        assert_eq!(code.matches("drag_start(").count(), drags, "{file}");
    }

    let center = film_body("stage.rs", "fn free_drag_center(");
    let found = places(&center, &["Free::Path", "Free::Start"]);
    assert!(found.is_sorted(), "{center}");
    assert!(center.contains("picture_covers("), "{center}");

    let mut listing = Vec::new();
    for folder in ["src/harness_routes", "tests/tutorial_videos"] {
        for file in sources(folder, "rs") {
            if file.literals().iter().any(|text| text.text == "StatusPill") {
                listing.push(file.path().to_owned());
            }
        }
    }
    assert_eq!(listing, ["src/harness_routes/clear_area.rs"]);
}

#[test]
fn the_optical_export_is_opened_from_the_toolbar() {
    let route = flat(&film("scripts/optical_routes.rs").code_and_strings());
    let found = places(
        &route,
        &[
            "film_render_route(RENDER_EXPORT_OPENED",
            "\"Include Optical Diagnostics (4 Samples/Pixel)\"",
            "\"Start Export\"",
        ],
    );
    assert!(found.is_sorted(), "{route}");
    for gone in [
        "film_command(",
        "\"Custom\"",
        "\"Width in Pixels\"",
        "click_and_type(",
    ] {
        assert!(!route.contains(gone), "optical_routes.rs holds {gone}");
    }

    let seed = spoken_body(&film("config.rs"), "fn seed_for(").expect("the seed of a lesson");
    for form in ["viewing-optical-diagnostics", "with_table(SMALL_STILL)"] {
        assert!(seed.contains(form), "{form}: {seed}");
    }

    let profile = source("src/harness_kit/profile.rs");
    // The trait declares the function first; the signature with its brace is the implementation.
    let written = body(&profile, "fn seed_settings(&self, seed: &SettingsSeed) {")
        .expect("the seed is written");
    assert!(written.contains(".text()"), "{written}");
    assert!(
        !profile
            .literals()
            .iter()
            .any(|text| text.text.contains("[settings.update_check]")),
        "the text of the existing install stands in profile.rs again"
    );
}

#[test]
fn a_tier_command_opens_the_rows_menu() {
    let file = "perform_actions/command_bar.rs";
    assert!(menu_before_palette(&film_body(file, "fn film_command(")));
    assert!(menu_before_palette(
        "{ if let Some(l) = c.row_menu_label() {} self.film_palette_command(c) }"
    ));
    assert!(!menu_before_palette(
        "{ self.film_palette_command(c); c.row_menu_label(); }"
    ));
    assert!(!menu_before_palette("{ self.film_palette_command(c) }"));
    assert!(!film(file).code().contains("REMOVE_BUTTON"));
}

/// How often the code of a recipe types a signed angle.
fn signed_angles(recipe: &SourceText) -> usize {
    // A line break after the bracket must not hide the angle.
    let code = flat(&recipe.code_and_strings()).replace("( ", "(");
    ["TierEntry::add(\"-", ".angle(\"-"]
        .iter()
        .map(|form| code.matches(form).count())
        .sum()
}

#[test]
fn no_video_types_a_signed_angle() {
    let sample = |text: &str| SourceText::new("a.rs", text).expect("read sample");
    assert_eq!(signed_angles(&sample("TierEntry::add(\"-40\", 2")), 1);
    assert_eq!(signed_angles(&sample("TierEntry::add(\n    \"-40\", 2")), 1);
    assert_eq!(signed_angles(&sample("tier.angle(\"-40\")")), 1);
    assert_eq!(signed_angles(&sample("// TierEntry::add(\"-40\", 2")), 0);

    let recipes = sources("tests/tutorial_videos", "rs");
    assert!(
        recipes
            .iter()
            .any(|file| file.code().contains("TierEntry::add(")),
        "no recipe was read"
    );
    for file in &recipes {
        assert_eq!(signed_angles(file), 0, "{}", file.path());
    }
}

/// The comments of `file`, each run of comment lines joined and folded.
fn comment_runs(file: &SourceText) -> Vec<String> {
    let mut runs: Vec<String> = Vec::new();
    for comment in file.comments() {
        match runs.last_mut() {
            Some(run) if !comment.starts_paragraph => {
                run.push(' ');
                run.push_str(&comment.text);
            }
            _ => runs.push(comment.text),
        }
    }
    runs.iter().map(|run| flat(run)).collect()
}

/// Sentences about the dispatch and the routes that are not so, or that tell the past.
const WRONG_SENTENCES: [&str; 9] = [
    "match in `scripts.rs`",
    "registry in `scripts.rs`",
    "registry lives in `scripts.rs`",
    "arms that call these",
    "the arms below",
    "turned sideways",
    "F2 and typing",
    "always 0 now",
    "are shared now",
];

#[test]
fn the_registry_is_the_dispatch_the_comments_name() {
    let dispatch = film_body("scripts.rs", "fn explicit_script(");
    assert!(dispatch.contains("script_table::all_actions()"), "{dispatch}");

    let mut files = sources("tests/tutorial_videos/scripts", "rs");
    assert!(!files.is_empty(), "no route file was read");
    files.push(film("scripts.rs"));
    files.push(film("event_extras/color_variant_routes.rs"));
    let mut found = Vec::new();
    for file in &files {
        for run in comment_runs(file) {
            for wrong in WRONG_SENTENCES {
                if run.contains(wrong) {
                    found.push(format!("{}: {wrong}", file.path()));
                }
            }
        }
    }
    assert_eq!(found, [] as [String; 0]);

    assert!(!film("scripts/script_table.rs").text().contains("sideways"));
    let manual = comment_runs(&film("scripts/manual_tier_routes.rs"));
    assert!(
        manual.iter().any(|run| run.contains("script_table.rs")),
        "{manual:#?}"
    );
}

#[test]
fn the_filmed_form_asks_what_it_shows() {
    let tier = film_body("perform_routes.rs", "fn film_tier_from(");
    let left = tier.find("entry_left(").expect("the form is compared");
    let fill = tier.find("fill_tier_fields(").expect("the form is filled");
    assert!(left < fill, "{tier}");

    for item in ["fn film_steps(", "fn film_mirror_tier("] {
        let code = film_body("perform_actions.rs", item);
        assert!(code.contains("fill_toolbar_field("), "{item}");
        assert!(!code.contains("type_toolbar_field("), "{item}");
        assert!(!code.contains("click_and_type("), "{item}");
    }

    let fill = film_body("perform_actions.rs", "fn fill_toolbar_field(");
    let asked = fill.find("reads_already(").expect("the field is read");
    let typed = fill.find("type_toolbar_field(").expect("the field is typed");
    assert!(asked < typed, "{fill}");

    let concave = film_body("perform_routes/concave.rs", "fn film_add_concave_tier(");
    assert!(concave.contains("concave_steps("), "{concave}");
    assert!(!concave.contains("choose_stroke(false"), "{concave}");
}

#[test]
fn the_row_before_the_edit_is_read_before_the_first_key() {
    let tier = film_body("perform_routes.rs", "fn film_tier_from(");
    let fill = tier.find("fill_tier_fields(").expect("the form is filled");
    for read in ["tier_form_fields(", "row_count()"] {
        let at = tier.find(read).expect(read);
        assert!(at < fill, "{read}: {tier}");
    }

    let commit = film_body("perform_routes.rs", "fn commit_and_check_tier(");
    assert!(commit.contains("supplied_tier_mismatch("), "{commit}");
    assert!(commit.contains("omitted_field_changed("), "{commit}");
    assert!(!commit.contains("tier_row_values"), "{commit}");

    let helpers = film("perform_routes/row_helpers.rs").code();
    assert!(!helpers.contains("fn tier_row_values("));
    assert!(!helpers.contains("TierRowValues"));
}

#[test]
fn a_row_selection_turns_the_wheel_only_out_of_view() {
    let file = "perform_routes/row_helpers.rs";
    let reveal = film_body(file, "fn reveal_tier_row(");
    let look = reveal.find("row_point_on_view(").expect("the row is looked for");
    let scroll = reveal.find("scroll_near_row(").expect("the wheel can turn");
    assert!(look < scroll, "{reveal}");
    assert!(film_body(file, "fn scroll_near_row(").contains("wheel_to_row("));
    assert!(!film(file).code().contains("wheel_across("));
}

#[test]
fn a_filmed_commit_is_read_from_the_design() {
    let file = "perform_actions.rs";
    for (item, forms, selections) in [
        ("fn film_tier_note(", &["wait_stored("][..], 1),
        ("fn film_cheater_offset(", &["wait_stored("][..], 1),
        ("fn wait_stored(", &["editor_design()"][..], 0),
        ("fn film_gear_index_offset(", &["require_setting("][..], 0),
        ("fn film_yield(", &["require_setting("][..], 0),
        (
            "fn require_setting(",
            &["setting_mismatch(", "editor_design()"][..],
            0,
        ),
    ] {
        let code = film_body(file, item);
        for form in forms {
            assert!(code.contains(form), "{item} has no {form}");
        }
        assert_eq!(
            code.matches("film_select_tier(").count(),
            selections,
            "{item}"
        );
    }

    let offset = film_body(file, "fn film_gear_index_offset(");
    let asked = offset.find("require_setting(").expect("the design is asked");
    let escape = offset.rfind("press_keys(").expect("the sheet is closed");
    assert!(asked < escape, "{offset}");

    assert!(!film(file).code().contains("get_design_gear_index_offset"));
    for source in sources("tests/tutorial_videos", "rs") {
        assert!(
            !source.code().contains("reselect_tier_to_verify_commit"),
            "{}",
            source.path()
        );
    }
}

/// Whether a route makes its one `press` and never a second try.
fn tries_once(body: &str, press: &str) -> Result<(), &'static str> {
    let code = flat(body);
    let loops_over = code
        .split_once("for ")
        .is_some_and(|(_, rest)| rest.contains(" in "));
    if loops_over || code.contains("loop {") {
        return Err("loops");
    }
    if code.matches(press).count() > 1 {
        return Err("clicks twice");
    }
    if code.contains("click_and_invoke(") {
        return Err("old click");
    }
    if code.contains(press) {
        Ok(())
    } else {
        Err("no click")
    }
}

#[test]
fn no_filmed_route_tries_twice() {
    let helpers = "perform_routes/row_helpers.rs";
    for (file, item) in [
        (helpers, "fn click_tier_row("),
        (helpers, "fn commit_tier_form("),
        ("perform_actions.rs", "fn type_toolbar_field("),
    ] {
        let body = film_body(file, item);
        assert_eq!(tries_once(&body, "click_aimed("), Ok(()), "{item}");
    }
    for (file, item, press) in [
        ("director.rs", "fn press_next(", "click_aimed("),
        (
            "scripts/setup_routes.rs",
            "fn ensure_design_place(",
            "click_aimed(",
        ),
        ("attached.rs", "fn type_secondary(", "click_in_window("),
    ] {
        let body = film_body(file, item);
        assert_eq!(tries_once(&body, press), Ok(()), "{item}");
    }
    for (sample, expected) in [
        ("{ film.click_aimed(\"x\", look)?; }", Ok(())),
        (
            "{ for _ in 0..2 { film.click_aimed(\"x\", look)?; } }",
            Err("loops"),
        ),
        (
            "{ film.click_aimed(\"x\", a)?; film.click_aimed(\"x\", b)?; }",
            Err("clicks twice"),
        ),
        (
            "{ film.click_and_invoke(&spot)?; film.click_aimed(\"x\", a)?; }",
            Err("old click"),
        ),
        ("{ wait_for(b); }", Err("no click")),
    ] {
        assert_eq!(tries_once(sample, "click_aimed("), expected, "{sample}");
    }
    let window_press = "{ film.click_in_window(w, &spot)?; }";
    assert_eq!(tries_once(window_press, "click_in_window("), Ok(()));
    assert_eq!(
        tries_once(window_press, "click_aimed("),
        Err("no click")
    );
    assert_eq!(
        tries_once("{ loop { film.click_aimed(\"x\", a)?; } }", "click_aimed("),
        Err("loops")
    );
    let commit = film_body(helpers, "fn commit_tier_form(");
    assert_eq!(commit.matches("press_keys(").count(), 1, "{commit}");
}

#[test]
fn the_deep_solve_setup_opens_one_design() {
    let file = "scripts/open_routes.rs";
    let gone = hits(
        "deep_solve_setup",
        &film(file),
        &["MAX_DESIGNS", "fn open_imported_library_design("],
    );
    assert_eq!(gone.len(), 0, "the trial loop is back");

    let setup = flat(&film_body(file, "fn film_catalogue_setup("));
    for (call, times) in [
        ("deep_solve_design(", 1),
        ("search_library_for(", 1),
        ("open_row(", 1),
        ("for ", 0),
    ] {
        assert_eq!(setup.matches(call).count(), times, "{call}: {setup}");
    }
}

/// Which of the calls that send input to the window occur in the code of a route.
fn sends_input(body: &str) -> Vec<&'static str> {
    [
        "film_command(",
        "click_",
        "press_keys(",
        "press_label(",
        "type_text(",
    ]
    .into_iter()
    .filter(|call| body.contains(call))
    .collect()
}

#[test]
fn the_auto_solve_lesson_never_presses_solve() {
    let file = "perform_routes.rs";
    let item = "fn wait_for_auto_solve(";
    let wait = film_body(file, item);
    assert_eq!(sends_input(&wait), [] as [&str; 0], "{wait}");
    assert!(wait.contains("Err("), "{wait}");
    let spoken = spoken_body(&film(file), item).expect("the wait is there");
    assert!(
        spoken.contains(
            "auto-solve did not solve the edit by itself within 10 s, and the step says not to \
             press Solve"
        ),
        "{spoken}"
    );

    for (sample, expected) in [
        (
            "{ self.film_command(FilmCommand::Solve) }",
            &["film_command("][..],
        ),
        ("{ self.click_and_invoke(&spot)?; }", &["click_"][..]),
        ("{ Err(\"late\".into()) }", &[][..]),
    ] {
        assert_eq!(sends_input(sample), expected, "{sample}");
    }
    assert!(film_body(file, "fn drive_perform(").contains("self.wait_for_auto_solve()"));
}

#[test]
fn the_tune_chart_is_opened_before_it_is_searched() {
    let step = spoken_body(
        &film("scripts/tuning_routes.rs"),
        "fn film_tune_show_chart(",
    )
    .expect("the last step is there");
    let link = "\"Show sweep\"";
    let chart = "\"Tune Metric Curves\"";
    assert_eq!(step.matches(link).count(), 1, "{step}");
    assert_eq!(step.matches(chart).count(), 1, "{step}");
    let press = step
        .find("click_and_invoke(&link)")
        .expect("the link is pressed");
    assert!(step.find(link) < Some(press), "{step}");
    assert!(Some(press) < step.find(chart), "{step}");
}

#[test]
fn a_search_in_the_form_ends_where_the_form_ends() {
    let file = "perform_inputs.rs";
    let search = film_body(file, "fn inspector_form_control(");
    assert_eq!(search.matches("turn_form(").count(), 3, "{search}");
    assert!(!search.contains("scroll_inspector("), "{search}");
    let folded = flat(&search);
    for turned in [
        "self.turn_form(3000.0)?;",
        "if !self.turn_form(-delta)? && !saw_control { return Ok(None); }",
    ] {
        assert!(folded.contains(turned), "{turned}: {search}");
    }

    let turn = film_body(file, "fn turn_form(");
    let looks: Vec<usize> = turn
        .match_indices("form_landmarks()")
        .map(|(at, _)| at)
        .collect();
    let &[before, after] = looks.as_slice() else {
        panic!("the form is not looked at twice: {turn}");
    };
    let wheel = turn.find("scroll_inspector(").expect("the wheel turns");
    assert!(before < wheel && wheel < after, "{turn}");
    assert!(turn.contains("form_moved("), "{turn}");
    assert!(
        film(file)
            .code()
            .contains("const MAX_FORM_TURNS: usize = 32;")
    );
}

#[test]
fn the_undo_lessons_name_the_rows_they_show() {
    let table = flat(&film("scripts/script_table.rs").code_and_strings());
    for call in [
        "film_undo_redo_history(\"Step2\", 2, &[\"Step1\", \"Step2\", \"Step3\"])",
        "film_undo_redo_history(\"Crown Main (2)\", 2, &[\"Crown Main (2)\"])",
    ] {
        assert!(table.contains(call), "{call}");
    }

    let route = film_body(
        "scripts/manual_tier_routes.rs",
        "fn film_undo_redo_history(",
    );
    assert!(!route.contains("Step"), "{route}");
    assert!(flat(&route).contains("for name in shown"), "{route}");
}

#[test]
fn no_route_turns_the_tier_table_back() {
    let videos = sources("tests/tutorial_videos", "rs");
    let found = |forms: &[&str]| -> Vec<String> {
        videos
            .iter()
            .flat_map(|file| hits("tier_table_turns", file, forms))
            .map(|breach| breach.path)
            .collect()
    };
    assert_eq!(
        found(&[
            "unturn_table(",
            "SIDEWAYS_TURN",
            "film_indices_tip_popup(",
            "row_chip_for_row(",
        ]),
        [] as [String; 0]
    );
    for form in ["fn film_indices_tip(", "fn indices_tooltip_open("] {
        let paths = found(&[form]);
        assert_eq!(paths.len(), 1, "{form}: {paths:?}");
        assert!(paths[0].ends_with("manual_tier_routes.rs"), "{form}: {paths:?}");
    }
    let turned_elsewhere = found(&["wheel_across("])
        .iter()
        .any(|path| !path.ends_with("perform_inputs.rs"));
    if !turned_elsewhere {
        assert_eq!(found(&["fn wheel_across("]), [] as [String; 0]);
    }
}

/// The code of the signature of the function `item`, up to its first brace.
fn signature<'a>(code: &'a str, item: &str) -> &'a str {
    code.split_once(item)
        .and_then(|(_, rest)| rest.split_once('{'))
        .unwrap_or_else(|| panic!("there is no {item}"))
        .0
}

#[test]
fn the_framing_has_no_silent_way() {
    let stage = film("stage.rs");
    let code = stage.code();
    for item in ["fn frame(", "fn drag_camera(", "fn wheel_zoom_to_fit("] {
        let found = signature(&code, item);
        assert!(!found.contains("filmed"), "{item}{found}");
    }
    let staged = signature(&code, "fn stage(");
    assert!(staged.contains("filmed"), "{staged}");
}

#[test]
fn no_filmed_route_walks_a_list_with_the_arrow_keys() {
    let material = film_body("perform_actions.rs", "fn film_material(");
    assert!(material.contains("choose_material("), "{material}");
    assert!(!material.contains("press_keys("), "{material}");
    let list = film_body("perform_routes/new_design.rs", "fn choose_in_list(");
    assert!(list.contains("pick_entry("), "{list}");
    assert!(!list.contains("press_keys("), "{list}");

    let homes: Vec<String> = sources("src/harness_routes", "rs")
        .iter()
        .flat_map(|file| hits("list-entry", file, &["fn pick_entry("]))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(homes, ["src/harness_routes/lists.rs"]);

    let effects = film("scripts/render_effect_routes.rs");
    assert!(!effects.code().contains("choose_material_again"));
}

#[test]
fn an_aimed_click_looks_again_before_it_presses() {
    let click = film_body("perform_inputs.rs", "fn click_aimed(");
    let places: Vec<usize> = ["uncover(", "glide_to(", "aim_step(", "PointerPressed"]
        .iter()
        .map(|step| click.find(step).expect(step))
        .collect();
    assert!(places.is_sorted(), "{click}");
    assert!(!click.contains("rec.click_at("), "{click}");
}
