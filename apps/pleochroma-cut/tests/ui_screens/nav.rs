//! Getting to a state: selecting a library design, showing a place and a panel tab, loading a
//! design into the editor, selecting a tier, choosing the stone's material and the light.
//!
//! A click on a library row opens the design for editing once the selection has rested, so a
//! selected design is the editor's design a moment later. The helpers here wait for that.

use crate::{
    kit::{SCALE, Sc},
    library_shots::studio_card,
    support::{app::pump, reach},
};
use pleochroma::optics::raytracer::{LightingPreset, camera::is_table_up};
use pleochroma_cut::{
    BaselineModel, CuttingModeModel, EditorModel, LibraryModel, MainWindow, ParametersModel,
    SolidPreviewModel, ViewportModel, gui, harness_support,
};
use pleochroma_cut_test_support::{
    screens_gate::{self, Landing, StudioFigureState, StudioLook, StudioOwner},
    shot_rules::{self, drawn_at_size, picture_needs},
};
use pleochroma_editor::{
    live_deltas::DeltaFigure,
    rating::{caption_lighting, caption_material_suffix, scored_under_line},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

pub use pleochroma_cut_test_support::screens_gate::Opening;

/// How long a click on a library row may take to open its design for editing, in seconds, before
/// Load Selected is used instead.
const CLICK_OPEN_SECS: u64 = 15;
/// How long an opened design may take to solve and take the picture, in seconds.
const OPEN_SECS: u64 = 90;
/// How long the Solid picture may take to follow a change of its viewport's size, in seconds.
const SOLID_SECS: u64 = 10;
/// How long the separate figures worker may take to deliver the studio card, in seconds.
const STUDIO_FIGURES_SECS: u64 = 60;
/// The `ViewportModel.view_only_reason` of a library design held back by unsaved changes.
const REASON_UNSAVED: i32 = 1;

/// The design of the library shots (the dodecagon of the main screen).
pub const STUDIO: &str = "45.148 SplitChecker 12";
/// The material of both studio shots, as the material list names it.
const STUDIO_MATERIAL: &str = "Grossular Garnet (Tsavorite)";
/// The design of the editor shots.
pub const FVS: &str = "41.029B FVS-65";
/// The design of the Optimize and Retarget run shots.
pub const OPT_DESIGN: &str = "Astryx Star";
/// The crown tier the editor shots select.
pub const CROWN_TIER: &str = "C3";
/// The lighting of the main screen, as the lighting list names it.
pub const RING_LIGHTS: &str = LightingPreset::RingLights.title();
/// The Grading tray, as the lighting list names it.
pub const GRADING_TRAY: &str = LightingPreset::IsoHemisphere.title();
/// The light tent, as the lighting list names it.
pub const LIGHT_TENT: &str = LightingPreset::LightTent.title();

/// A library row.
#[derive(Clone, Debug)]
pub struct Design {
    /// The catalogue entry id.
    pub id: i32,
    /// The title as the list shows it.
    pub title: String,
}

/// The design called `title` among the rows the list shows, letter case ignored.
fn find_row(ui: &MainWindow, title: &str) -> Result<Design, String> {
    let rows: Vec<Design> = ui
        .global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .map(|row| Design {
            id: row.id,
            title: row.title.to_string(),
        })
        .collect();
    let titles: Vec<String> = rows.iter().map(|row| row.title.clone()).collect();
    let index = screens_gate::exact_name("design", &titles, title)?;
    rows.into_iter()
        .nth(index)
        .ok_or_else(|| format!("the list lost the row of {title:?}"))
}

/// The full name in the viewport's material list that equals `wanted`.
fn listed_material(viewport: &ViewportModel<'_>, wanted: &str) -> Result<String, String> {
    let options: Vec<String> = viewport
        .get_material_options()
        .iter()
        .map(String::from)
        .collect();
    let index = screens_gate::exact_name("material", &options, wanted)?;
    Ok(options.get(index).cloned().unwrap_or_default())
}

/// Whether the editor's design is solved and at rest.
fn is_solved(editor: &EditorModel<'_>) -> bool {
    let state = format!("{:?}", editor.get_solve_state()).to_lowercase();
    shot_rules::solved(editor.get_solve_running(), &state)
}

/// Whether the design a click opened has landed in the editor, solved, and owns the picture; the
/// exact rule (the clicked entry, a new design epoch, a frame traced after the click) is
/// `screens_gate::design_landed`, unit-tested in the support crate.
fn design_landed(ui: &MainWindow, opening: Option<Opening>) -> bool {
    let editor = ui.global::<EditorModel>();
    let settled = ui.global::<ViewportModel>().get_view_owner() == 1
        && editor.get_has_design()
        && is_solved(&editor);
    screens_gate::design_landed(
        settled,
        opening,
        Landing {
            selected_entry: ui.global::<LibraryModel>().get_selected_entry_id(),
            design_epoch: harness_support::design_revision().map(|(epoch, _)| epoch),
            // 0 is Solid and 3 the Diagram; every other view draws a traced picture.
            traces: !matches!(ui.global::<SolidPreviewModel>().get_view_mode(), 0 | 3),
            frames: harness_support::render_generation(),
            requested_generation: harness_support::editor_generation(),
            delivered_generation: harness_support::preview_job_generation(),
        },
    )
}

/// The same settled card is required on both sides of the capture.
#[derive(Debug, PartialEq, Eq)]
pub struct StudioFigureShot {
    owner: StudioOwner,
    entry: i32,
    mode: i32,
    reading: StudioReading,
    values: StudioValues,
}

#[derive(Debug, PartialEq, Eq)]
enum StudioReading {
    Editor((u64, u64)),
    Library(String),
}

type StudioValues = Vec<(&'static str, String)>;

const STUDIO_ROWS: [(DeltaFigure, &str); 5] = [
    (DeltaFigure::Brilliance, "Bril"),
    (DeltaFigure::Windowing, "Wind"),
    (DeltaFigure::Extinction, "Ext"),
    (DeltaFigure::Fire, "Fire"),
    (DeltaFigure::Scintillation, "Scint"),
];

fn studio_values(folded: bool, mut value: impl FnMut(DeltaFigure) -> String) -> StudioValues {
    STUDIO_ROWS
        .into_iter()
        .take(if folded { 3 } else { STUDIO_ROWS.len() })
        .map(|(figure, short)| (if folded { short } else { figure.label() }, value(figure)))
        .collect()
}

fn studio_editor_figures(
    ui: &MainWindow,
    entry: i32,
    folded: bool,
) -> Result<(StudioReading, StudioValues), String> {
    let revision = harness_support::design_revision().ok_or("the editor has no design revision")?;
    let rating = gui::harness_baseline_design_score(revision.1).and_then(|(_, score)| score);
    StudioFigureState::Editor {
        entry: harness_support::editor_source_entry_id(),
        at_rest: gui::harness_baseline_at_rest(),
        stale: ui.global::<BaselineModel>().get_stale(),
        rated: rating.is_some(),
    }
    .check(entry)?;
    let metrics = rating.ok_or("the current editor rating is unavailable")?;
    let values = studio_values(folded, |figure| {
        figure.value(&metrics).map_or_else(String::new, |value| {
            format!("{} %", figure.cell_text(value))
        })
    });
    Ok((StudioReading::Editor(revision), values))
}

fn studio_library_figures(
    viewport: &ViewportModel<'_>,
    entry: i32,
    folded: bool,
) -> Result<(StudioReading, StudioValues), String> {
    let (held_entry, held) = harness_support::held_stone().ok_or("the viewport holds no stone")?;
    let scored = viewport.get_figures_scored_line();
    let expected = scored_under_line(caption_lighting(LightingPreset::RingLights), None);
    let matching_light = scored.as_str() == expected
        || scored.as_str() == expected + &caption_material_suffix(STUDIO_MATERIAL);
    StudioFigureState::Library {
        entry: held_entry,
        held: &held,
        measured_stone: &viewport.get_figures_stone(),
        measured: viewport.get_figures_measured(),
        no_light: viewport.get_figures_no_light(),
        failure: &viewport.get_figures_failure(),
        matching_view: matching_light
            && viewport.get_figures_table_up() == is_table_up(harness_support::camera_pose().1),
    }
    .check(entry)?;

    let percent = if folded { "" } else { " %" };
    let values = studio_values(folded, |figure| match figure {
        DeltaFigure::Brilliance => format!("{}{percent}", viewport.get_brilliance_pct().round()),
        DeltaFigure::Windowing => format!("{}{percent}", viewport.get_windowing_pct().round()),
        DeltaFigure::Extinction => format!("{}{percent}", viewport.get_extinction_pct().round()),
        DeltaFigure::Fire if viewport.get_figures_fire_measured() => {
            format!("{:.1} %", viewport.get_fire_index())
        }
        DeltaFigure::Scintillation if viewport.get_figures_scintillation_measured() => {
            format!("{} %", viewport.get_scintillation_pct().round())
        }
        _ => String::new(),
    });
    Ok((StudioReading::Library(held), values))
}

impl Sc<'_, '_> {
    /// Waits until the editor's design has solved after the change `after` ("an angle change").
    ///
    /// The queued change is drained first: the solve starts after a debounce timer.
    ///
    /// # Errors
    ///
    /// The design does not solve.
    pub fn solved(&self, after: &str) -> Result<(), String> {
        pump(1200);
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        reach("the solve", Duration::from_secs(180), || is_solved(&editor))
            .map_err(|_| format!("the design did not solve after {after}"))
    }

    /// Requests one angle edit. The caller waits for the solve its shot needs.
    pub(super) fn nudge_tier(&self, position: i32, degrees: f32) {
        self.ui().global::<EditorModel>().invoke_nudge_angle(position, degrees);
    }

    /// Changes the angle of each tier by its number of degrees and solves after each, so that
    /// each change is a step of its own.
    ///
    /// A pair is `(position of the tier, change in degrees)`.
    ///
    /// # Errors
    ///
    /// The design does not solve after a change.
    pub fn nudge_tiers(&self, nudges: &[(i32, f32)]) -> Result<(), String> {
        for &(position, degrees) in nudges {
            self.nudge_tier(position, degrees);
            self.solved("an angle change")?;
        }
        Ok(())
    }

    /// Opens Cutting Mode on the editor's design and waits for its steps.
    ///
    /// # Errors
    ///
    /// Cutting Mode does not open, or says why it cannot.
    pub fn open_cutting_mode(&self) -> Result<(), String> {
        let ui = self.ui();
        let cutting = ui.global::<CuttingModeModel>();
        cutting.invoke_open_cutting_mode();
        let ready = Self::wait(30, || {
            !cutting.get_busy() && (cutting.get_step_count() > 0 || !cutting.get_error().is_empty())
        });
        if ready && cutting.get_error().is_empty() {
            Ok(())
        } else {
            Err(format!(
                "cutting mode did not open: {}",
                cutting.get_error()
            ))
        }
    }

    /// Selects the library design called `title` and waits until the picture shows it: as the
    /// library row, or as the editor's design when the click has already opened it for editing.
    ///
    /// # Errors
    ///
    /// The library has no such design, its detail does not load, or the picture never shows it.
    pub fn select_design(&self, title: &str) -> Result<Design, String> {
        let ui = self.ui();
        let selected_before = ui.global::<LibraryModel>().get_selected_entry_id();
        let epoch_before = harness_support::design_revision().map(|(epoch, _)| epoch);
        let frames_before = harness_support::render_generation();
        let design = self.select_row(title)?;
        self.opening.set(Some(Opening {
            epoch_before,
            frames_before,
            id: design.id,
            reopens: selected_before != design.id,
        }));
        // The row's planes come after its detail text (a worker reads and solves the design
        // file): until they land the picture is still the placeholder or the design before. The
        // picture is then the row's (owner 2) or, once the click has opened the design for
        // editing, the editor's (owner 1).
        let viewport = ui.global::<ViewportModel>();
        if !Self::wait(60, || matches!(viewport.get_view_owner(), 1 | 2)) {
            return Err(format!("{title:?} did not take the viewport"));
        }
        pump(400);
        self.ctx.app.clear_notice();
        Ok(design)
    }

    /// Selects the library design called `title`, searching for it when the first page of the
    /// list does not hold it (the search is cleared again afterwards), and waits for its detail.
    /// The selection starts the open for editing after its short rest; this does not wait for it.
    ///
    /// # Errors
    ///
    /// The library has no such design, or its detail does not load.
    pub fn select_row(&self, title: &str) -> Result<Design, String> {
        let ui = self.ui();
        let library = ui.global::<LibraryModel>();
        let mut searched = false;
        let mut found = find_row(&ui, title);
        if found.is_err() {
            searched = true;
            library.set_search_text(title.into());
            library.invoke_search_changed(title.into());
            if Self::wait(30, || find_row(&ui, title).is_ok()) {
                found = find_row(&ui, title);
            }
        }
        // The error names the similar designs: none of them is taken in place of this one.
        let design = found?;
        library.invoke_select_diagram(design.id);
        let selected = Self::wait(30, || {
            library.get_selected_entry_id() == design.id
                && !library.get_current_detail().title.is_empty()
        });
        if !selected {
            return Err(format!("the detail of {title:?} did not load"));
        }
        if searched {
            library.set_search_text("".into());
            library.invoke_search_changed("".into());
            if !Self::wait(30, || library.get_diagram_list().row_count() > 1) {
                return Err("the list did not fill again after the search was cleared".to_owned());
            }
        }
        self.ctx.app.clear_notice();
        Ok(design)
    }

    /// Shows place `tab` (0 the Design place, 1 Cutting Instructions, 2 Files & Downloads).
    pub fn show_tab(&self, tab: i32) {
        let ui = self.ui();
        ui.set_active_tab(tab);
        ui.invoke_active_tab_changed();
        pump(400);
    }

    /// Shows the Design place with the design the last click opened: waits for it to land in the
    /// editor and solve, then frames the stone.
    ///
    /// # Errors
    ///
    /// The design the click selected did not land, so the picture would show an older one, or
    /// the stone is not drawn.
    pub fn show_design(&self) -> Result<(), String> {
        self.show_tab(0);
        let ui = self.ui();
        let opening = self.opening.get();
        if !Self::wait(OPEN_SECS, || design_landed(&ui, opening)) {
            return Err(format!(
                "the design the click selected did not land in the editor within {OPEN_SECS} s: {opening:?}"
            ));
        }
        pump(400);
        self.fit_camera()
    }

    /// Shows tab `tab` of the Design place's side panel (0 Tiers, 1 Stone, 2 Lighting, 3 Render)
    /// and unfolds the panel.
    pub fn show_panel(&self, tab: i32) {
        let ui = self.ui();
        ui.global::<ParametersModel>().invoke_show_panel(tab);
        pump(600);
    }

    /// Folds the Design place's side panel to its rail.
    pub fn fold_panel(&self) {
        let ui = self.ui();
        ui.global::<ParametersModel>().invoke_collapse();
        pump(600);
    }

    /// Shows the Design place on its Tiers tab and frames the stone.
    ///
    /// # Errors
    ///
    /// The stone is not drawn.
    pub fn show_tiers(&self) -> Result<(), String> {
        self.show_tab(0);
        self.show_panel(0);
        self.fit_camera()
    }

    /// Frames the stone with the viewport's Fit pose (the pose pills' "Fit": the whole stone in
    /// the picture on screen, orbit angle kept). Fit redraws the picture itself; the capture
    /// waits for it.
    ///
    /// # Errors
    ///
    /// There is no solid picture to frame.
    pub fn fit_camera(&self) -> Result<(), String> {
        let ui = self.ui();
        let solid = ui.global::<SolidPreviewModel>();
        crate::support::reach("the solid picture", Duration::from_secs(60), || {
            solid.get_has_solid()
        })?;
        pump(300);
        ui.global::<ViewportModel>().invoke_set_view(5);
        Ok(())
    }

    /// Waits until the Solid picture is drawn at the size its viewport has now: a resize, a side
    /// panel or a banner redraws it on a worker a moment later. [`Sc::settle_picture`] asks it.
    ///
    /// # Errors
    ///
    /// The picture keeps another size.
    pub(crate) fn settle_solid(&self) -> Result<(), String> {
        let ui = self.ui();
        let solid = ui.global::<SolidPreviewModel>();
        let view = || [solid.get_viewport_width(), solid.get_viewport_height()];
        let drawn = || {
            let size = solid.get_image().size();
            [size.width, size.height]
        };
        let fits = Self::wait(SOLID_SECS, || drawn_at_size(view(), SCALE, drawn()));
        if fits {
            pump(100);
            return Ok(());
        }
        Err(format!(
            "the Solid picture is {:?} px in a viewport of {:?} logical px after {SOLID_SECS} s{}",
            drawn(),
            view(),
            harness_support::hover_diagnostic_snapshot()
                .frames
                .describe()
        ))
    }

    /// Selects the library design `title`, lets the click open it for editing (Load Selected
    /// opens it when the click holds back), shows the Design place on its Tiers tab and waits for
    /// the solve and the solid.
    ///
    /// # Errors
    ///
    /// The design is not found, does not load, or does not solve.
    pub fn open_in_editor(&self, title: &str) -> Result<(), String> {
        self.select_row(title)?;
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        let has_tiers = || editor.get_has_design() && editor.get_tiers().row_count() > 0;
        if !Self::wait(CLICK_OPEN_SECS, has_tiers) {
            editor.invoke_load_selected();
        }
        let loaded = Self::wait(90, has_tiers);
        if !loaded {
            return Err(format!("{title:?} did not load into the editor"));
        }
        if editor.get_unsaved_dialog_open() {
            return Err("the editor asked about unsaved changes on a fresh app".to_owned());
        }
        self.show_tiers()?;
        let solved = Self::wait(180, || editor.get_facet_count() > 0 && is_solved(&editor));
        if !solved {
            return Err(format!(
                "{title:?} is not solved: state {:?}, status {:?}",
                editor.get_solve_state(),
                editor.get_status_text().to_string()
            ));
        }
        // Framed again now that the solid is the solved design's.
        self.fit_camera()?;
        // The offer to set the material of the catalogue's refractive index is a banner in the
        // design panel; dismissing it changes nothing in the design.
        editor.invoke_material_suggestion_dismiss();
        pump(600);
        self.ctx.app.clear_notice();
        Ok(())
    }

    /// Selects the tier row called `wanted`. Returns the name of the row.
    ///
    /// # Errors
    ///
    /// The design has no tier of that name.
    pub fn select_tier(&self, wanted: &str) -> Result<String, String> {
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        let names: Vec<String> = editor
            .get_tiers()
            .iter()
            .map(|tier| tier.name.to_string())
            .collect();
        let is_wanted = |name: &String| name.split('/').any(|part| part.trim() == wanted);
        let position = names
            .iter()
            .position(is_wanted)
            .ok_or_else(|| format!("no tier {wanted} among {names:?}"))?;
        editor.set_selected_tier_index(i32::try_from(position).unwrap_or(-1));
        pump(800);
        Ok(names.get(position).cloned().unwrap_or_default())
    }

    /// Shows the picture's view mode `mode` (0 Solid, 1 Path-Traced, 2 Solid + Path-Traced,
    /// 3 Diagram, 4 Ray-Traced, 5 Solid + Ray-Traced) and waits for the Solid or Diagram layer
    /// it draws; a traced picture is waited for with [`Sc::wait_live`].
    ///
    /// # Errors
    ///
    /// The layer is not drawn.
    pub fn set_view_mode(&self, mode: i32) -> Result<(), String> {
        let ui = self.ui();
        let solid = ui.global::<SolidPreviewModel>();
        if picture_needs(false, true, mode).traced {
            self.publish_quality();
        }
        solid.set_view_mode(mode);
        pump(300);
        crate::support::reach(
            "the solid picture",
            Duration::from_secs(60),
            || match mode {
                3 => solid.get_has_diagram(),
                0 | 2 | 5 => solid.get_has_solid(),
                _ => true,
            },
        )
    }

    /// Shows inspector tab `tab` (0 Tier, 1 Preform, 2 Optimize, 4 History; 3 is not used).
    pub fn set_inspector_tab(&self, tab: i32) {
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        editor.set_inspector_collapsed(false);
        editor.set_inspector_tab(tab);
        pump(500);
    }

    /// Collapses the tier table of the Tiers tab so the inspector below it gets
    /// the column's height (at the shots' window size it is otherwise a strip of a few rows).
    pub fn expand_inspector(&self) {
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        editor.set_tier_table_collapsed(true);
        editor.set_inspector_collapsed(false);
        pump(500);
    }

    /// Makes the picture show the design with the material called `wanted` (letter case
    /// ignored). Returns the name that was chosen.
    ///
    /// While the picture is the editor's design the material is the design's own (the Stone tab's
    /// Material pick: an edit, so the design then has unsaved changes). While it is a library
    /// row, it is that row's view-only Material pick.
    ///
    /// # Errors
    ///
    /// The app has no such material, or the design does not take it.
    pub fn choose_material(&self, wanted: &str) -> Result<String, String> {
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        let name = listed_material(&viewport, wanted)?;
        if viewport.get_view_owner() == 1 {
            let editor = ui.global::<EditorModel>();
            let code = editor.invoke_apply_named_material(name.as_str().into(), 0.0);
            if code != 0 {
                return Err(format!("the design did not take {name} (answer {code})"));
            }
            self.solved("the material change")?;
            pump(800);
        } else {
            viewport.invoke_library_material_chosen(name.as_str().into());
            pump(300);
        }
        self.ctx.app.clear_notice();
        Ok(name)
    }

    /// Opens `open` in the editor, gives it an unsaved change, then selects the library design
    /// `row`: the click is held back and the picture shows the row view-only, with the side
    /// panel's line "This library design is shown view-only" on its Tiers tab.
    ///
    /// # Errors
    ///
    /// A design is not found or does not open, or the row is not held back.
    pub fn show_view_only(&self, open: &str, row: &str) -> Result<Design, String> {
        self.open_in_editor(open)?;
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        // A material other than the design's own is an edit.
        let current = viewport.get_design_material_name().to_string();
        let other = if current.to_lowercase().contains("spinel") {
            "Emerald"
        } else {
            "Spinel"
        };
        self.choose_material(other)?;
        let design = self.select_row(row)?;
        let held = Self::wait(60, || {
            viewport.get_view_owner() == 2 && viewport.get_view_only_reason() == REASON_UNSAVED
        });
        if !held {
            return Err(format!(
                "{row:?} was not shown view-only: owner {}, reason {}",
                viewport.get_view_owner(),
                viewport.get_view_only_reason()
            ));
        }
        self.settle_picture()?;
        self.ctx.app.clear_notice();
        Ok(design)
    }

    /// Chooses the lighting rig called `wanted` (letter case ignored).
    ///
    /// # Errors
    ///
    /// The app has no such rig.
    pub fn choose_lighting(&self, wanted: &str) -> Result<String, String> {
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        let options: Vec<String> = viewport
            .get_lighting_rigs()
            .iter()
            .map(|rig| rig.full_name.to_string())
            .collect();
        let index = screens_gate::exact_name("lighting rig", &options, wanted)?;
        let number = i32::try_from(index).unwrap_or(0);
        viewport.set_selected_lighting_index(number);
        viewport.invoke_lighting_changed(number);
        pump(300);
        self.ctx.app.clear_notice();
        Ok(options.get(index).cloned().unwrap_or_default())
    }

    /// Puts the studio picture under the ring lights and checks its garnet.
    /// An editor-owned picture keeps the open design's material.
    ///
    /// # Errors
    ///
    /// The named material or light is unavailable, or the view does not show the studio look.
    pub fn studio_look(&self) -> Result<StudioOwner, String> {
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        let owner = StudioOwner::from_code(viewport.get_view_owner())?;
        match owner {
            StudioOwner::Editor => {
                listed_material(&viewport, STUDIO_MATERIAL)?;
            }
            StudioOwner::Library => {
                self.choose_material(STUDIO_MATERIAL)?;
            }
        }
        self.choose_lighting(RING_LIGHTS)?;
        self.check_studio_look(owner)?;
        Ok(owner)
    }

    /// Requires the studio look to still hold after changing modes or settling a capture.
    ///
    /// # Errors
    ///
    /// The viewport has a different owner, material or selected light.
    pub fn check_studio_look(&self, owner: StudioOwner) -> Result<(), String> {
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        let lighting = usize::try_from(viewport.get_selected_lighting_index())
            .ok()
            .and_then(|index| viewport.get_lighting_rigs().row_data(index));
        StudioLook {
            owner: viewport.get_view_owner(),
            view_material: &viewport.get_view_material_name(),
            design_material: &viewport.get_design_material_name(),
            lighting: lighting.as_ref().map(|rig| rig.full_name.as_str()),
        }
        .check(owner, STUDIO_MATERIAL, RING_LIGHTS)
    }

    fn studio_figures(
        &self,
        owner: StudioOwner,
        entry: i32,
        mode: i32,
    ) -> Result<StudioFigureShot, String> {
        self.check_studio_look(owner)?;
        let ui = self.ui();
        if ui.get_active_tab() != 0
            || ui.global::<LibraryModel>().get_selected_entry_id() != entry
            || ui.global::<SolidPreviewModel>().get_view_mode() != mode
        {
            return Err("the studio shot has lost its selected design or view mode".into());
        }

        let (folded, labels) = studio_card(&self.view(), owner)?;
        let (reading, values) = match owner {
            StudioOwner::Editor => studio_editor_figures(&ui, entry, folded),
            StudioOwner::Library => {
                studio_library_figures(&ui.global::<ViewportModel>(), entry, folded)
            }
        }?;
        screens_gate::check_studio_figure_values(&values, &labels, folded)?;
        Ok(StudioFigureShot {
            owner,
            entry,
            mode,
            reading,
            values,
        })
    }

    /// Waits for the selected design's own rating to appear on the visible figures card.
    ///
    /// # Errors
    ///
    /// The current figures do not settle before the deadline.
    pub(crate) fn wait_studio_figures(
        &self,
        owner: StudioOwner,
        entry: i32,
        mode: i32,
    ) -> Result<StudioFigureShot, String> {
        let mut current = Err("the studio figures have not been read".to_owned());
        if Self::wait(STUDIO_FIGURES_SECS, || {
            current = self.studio_figures(owner, entry, mode);
            current.is_ok()
        }) {
            return current;
        }
        current.map_err(|detail| {
            format!("the studio figures did not settle within {STUDIO_FIGURES_SECS} s: {detail}")
        })
    }

    /// Refuses a capture if its card or underlying result changed while the picture settled.
    ///
    /// # Errors
    ///
    /// The current card is absent, unmeasured or different from the one checked before capture.
    pub(crate) fn check_studio_figures(&self, before: &StudioFigureShot) -> Result<(), String> {
        let after = self.studio_figures(before.owner, before.entry, before.mode)?;
        if after == *before {
            Ok(())
        } else {
            Err("the studio figures changed during capture".into())
        }
    }
}
