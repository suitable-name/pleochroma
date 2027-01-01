//! Materials and lighting used for the screenshot run's named looks.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_rules::SourceText;

use super::{first_strings, item_of, sample, screens};

fn checks_settled_studio(code: &str) -> bool {
    code.split_once("let owner = sc.studio_look()?;")
        .and_then(|(_, setup)| setup.split_once("let shot = sc.snap_main()?;"))
        .is_some_and(|(_, captured)| captured.contains("sc.check_studio_look(owner)?;"))
}

#[test]
fn both_studio_shots_check_the_same_look_after_settling() {
    let setup = "let owner = sc.studio_look()?;";
    let take = "let shot = sc.snap_main()?;";
    let check = "sc.check_studio_look(owner)?;";
    assert!(checks_settled_studio(&format!("{setup} {take} {check}")));
    assert!(!checks_settled_studio(&format!("{setup} {check} {take}")));
    assert!(!checks_settled_studio(&format!("{setup} {take}")));

    let files = screens();
    for shot in ["fn main_window(", "fn solid_rendering("] {
        let code = item_of(&files, "library_shots.rs", shot);
        assert!(checks_settled_studio(&code), "{shot}: {code}");
    }
    let look = item_of(&files, "nav.rs", "fn studio_look(");
    assert!(
        look.contains("listed_material(&viewport, STUDIO_MATERIAL)?"),
        "{look}"
    );
    assert!(look.contains("self.check_studio_look(owner)?"), "{look}");
    let settled = item_of(&files, "nav.rs", "fn check_studio_look(");
    for read in [
        "get_view_owner()",
        "get_view_material_name()",
        "get_design_material_name()",
        "get_selected_lighting_index()",
        "rig.full_name.as_str()",
        ".check(owner, STUDIO_MATERIAL, RING_LIGHTS)",
    ] {
        assert!(settled.contains(read), "{read}: {settled}");
    }
}

fn checks_studio_figures(code: &str, mode: i32, final_view_step: &str) -> bool {
    let set_mode = format!("sc.set_view_mode({mode})?;");
    let wait = format!("let figures = sc.wait_studio_figures(owner, design.id, {mode})?;");
    [
        "let owner = sc.studio_look()?;",
        set_mode.as_str(),
        final_view_step,
        wait.as_str(),
        "let shot = sc.snap_main()?;",
        "sc.check_studio_figures(&figures)?;",
    ]
    .into_iter()
    .try_fold(code, |remaining, step| {
        remaining.split_once(step).map(|(_, rest)| rest)
    })
    .is_some()
}

#[test]
fn the_studio_shots_check_current_figures_after_the_last_view_change_and_capture() {
    let setup = "let owner = sc.studio_look()?; sc.set_view_mode(0)?;";
    let view = "sc.fit_camera()?;";
    let wait = "let figures = sc.wait_studio_figures(owner, design.id, 0)?;";
    let take = "let shot = sc.snap_main()?;";
    let check = "sc.check_studio_figures(&figures)?;";
    assert!(checks_studio_figures(
        &format!("{setup} {view} {wait} {take} {check}"),
        0,
        view
    ));
    for wrong in [
        format!("{setup} {wait} {view} {take} {check}"),
        format!("{setup} {view} {take} {wait} {check}"),
        format!("{setup} {view} {wait} {check} {take}"),
        format!("{setup} {view} {wait} {take}"),
    ] {
        assert!(!checks_studio_figures(&wrong, 0, view), "{wrong}");
    }

    let files = screens();
    for (shot, mode, last) in [
        ("fn main_window(", 1, "sc.wait_live()?;"),
        ("fn solid_rendering(", 0, "sc.fit_camera()?;"),
    ] {
        let code = item_of(&files, "library_shots.rs", shot);
        assert!(checks_studio_figures(&code, mode, last), "{shot}: {code}");
    }

    let read = item_of(&files, "nav.rs", "fn studio_figures(");
    for dependency in [
        "studio_editor_figures(",
        "studio_library_figures(",
        "studio_card(",
        "check_studio_figure_values(",
    ] {
        assert!(read.contains(dependency), "{dependency}: {read}");
    }
    for call in ["fn wait_studio_figures(", "fn check_studio_figures("] {
        let code = item_of(&files, "nav.rs", call);
        assert!(code.contains("self.studio_figures("), "{call}: {code}");
    }
}

/// The calls whose first string is the name of a material.
const NAMING_CALLS: [&str; 10] = [
    "choose_material(",
    "take_axis_material(",
    "open_material_editor(",
    "stone_tab(",
    "stone_tab_of(",
    "stone_group(",
    "overlay(",
    "tiles_shot(",
    "combo_open(",
    "custom_editor(",
];

/// The material names the shots of `files` write down.
fn material_names_used(files: &[SourceText]) -> Vec<String> {
    let mut names = Vec::new();
    for file in files {
        let text = file.code_and_strings();
        for call in NAMING_CALLS {
            names.extend(first_strings(&text, call));
        }
        for constant in ["const RETARGET_TARGET", "const STUDIO_MATERIAL"] {
            let target = text
                .split_once(constant)
                .and_then(|(_, after)| after.split('"').nth(1));
            names.extend(target.map(str::to_owned));
        }
    }
    names.sort();
    names.dedup();
    names
}

#[test]
fn the_names_the_shots_use_exist() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { sc.choose_material(\"Opal (x)\")?; show_overlay(\"no\"); overlay(sc, m); b(\"no\"); }",
    );
    assert_eq!(material_names_used(&[control]), ["Opal (x)"]);
    let used = material_names_used(&screens());
    for expected in [
        "Grossular Garnet (Tsavorite)",
        "Sapphire",
        "Tanzanite",
        "Diamond",
        "Emerald",
        "Spinel",
        "Ametrine",
        "Precious Opal (White)",
        "Labradorite",
    ] {
        assert!(
            used.iter().any(|name| name == expected),
            "{expected}: {used:?}"
        );
    }
    let known = GemMaterial::all_materials();
    let unknown: Vec<&String> = used
        .iter()
        .filter(|name| !known.iter().any(|material| material.name == **name))
        .collect();
    assert_eq!(unknown, [] as [&String; 0]);
}
