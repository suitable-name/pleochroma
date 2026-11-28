//! Getting to a state: selecting a library design, showing a place and a panel tab, loading a
//! design into the editor, selecting a tier, choosing the stone's material and the light.
//!
//! A click on a library row opens the design for editing once the selection has rested, so a
//! selected design is the editor's design a moment later. The helpers here wait for that.

use crate::{kit::Sc, support::app::pump};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ParametersModel, SolidPreviewModel, ViewportModel,
};
use slint::{ComponentHandle, Model};

/// How long a click on a library row may take to open its design for editing, in seconds, before
/// Load Selected is used instead.
const CLICK_OPEN_SECS: u64 = 15;
/// How long an opened design may take to solve and take the picture, in seconds.
const OPEN_SECS: u64 = 90;
/// The `ViewportModel.view_only_reason` of a library design held back by unsaved changes.
const REASON_UNSAVED: i32 = 1;

/// The design of the library shots (the dodecagon of the main screen).
pub const STUDIO: &str = "45.148 SplitChecker 12";
/// The design of the editor shots.
pub const FVS: &str = "41.029B FVS-65";
/// The design of the Optimize and Retarget run shots.
pub const OPT_DESIGN: &str = "Astryx Star";
/// The crown tier the editor shots select.
pub const CROWN_TIER: &str = "C3";

/// A library row.
#[derive(Clone, Debug)]
pub struct Design {
    /// The catalogue entry id.
    pub id: i32,
    /// The title as the list shows it.
    pub title: String,
}

/// The listed design called `title` (exactly, else the first whose title contains it).
fn find_row(ui: &pleochroma_cut::MainWindow, title: &str) -> Option<Design> {
    let wanted = title.to_lowercase();
    let rows: Vec<Design> = ui
        .global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .map(|row| Design {
            id: row.id,
            title: row.title.to_string(),
        })
        .collect();
    rows.iter()
        .find(|row| row.title.to_lowercase() == wanted)
        .or_else(|| {
            rows.iter()
                .find(|row| row.title.to_lowercase().contains(&wanted))
        })
        .cloned()
}

/// Whether the design a click opened has landed in the editor, solved, and owns the picture.
fn design_landed(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    ui.global::<ViewportModel>().get_view_owner() == 1
        && editor.get_has_design()
        && !editor.get_solve_running()
        && editor.get_solve_state().as_str() == "solved"
}

impl Sc<'_, '_> {
    /// Selects the library design called `title` and waits until the picture shows it: as the
    /// library row, or as the editor's design when the click has already opened it for editing.
    ///
    /// # Errors
    ///
    /// The library has no such design, its detail does not load, or the picture never shows it.
    pub fn select_design(&self, title: &str) -> Result<Design, String> {
        let design = self.select_row(title)?;
        let ui = self.ui();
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
        if found.is_none() {
            searched = true;
            library.set_search_text(title.into());
            library.invoke_search_changed(title.into());
            let _ = Self::wait(30, || find_row(&ui, title).is_some());
            found = find_row(&ui, title);
        }
        let design = found.ok_or_else(|| format!("the library has no design called {title:?}"))?;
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
            let _ = Self::wait(30, || library.get_diagram_list().row_count() > 1);
        }
        self.ctx.app.clear_notice();
        Ok(design)
    }

    /// Shows place `tab` (0 the Design place, 1 Cutting Instructions, 2 Files & Downloads).
    pub fn show_tab(&self, tab: i32) {
        let ui = self.ui();
        ui.set_active_tab(tab);
        ui.invoke_active_tab_changed(tab);
        pump(400);
    }

    /// Shows the Design place with the design the last click opened: waits for it to land in the
    /// editor and solve, then frames the stone. A design the click could not open stays the
    /// library row on the picture; the wait ends and the shot shows that.
    pub fn show_design(&self) {
        self.show_tab(0);
        let ui = self.ui();
        let _ = Self::wait(OPEN_SECS, || design_landed(&ui));
        pump(400);
        self.fit_camera();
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
    pub fn show_tiers(&self) {
        self.show_tab(0);
        self.show_panel(0);
        self.fit_camera();
    }

    /// Frames the stone with the viewport's Fit pose (the pose pills' "Fit": the whole stone in
    /// the picture on screen, orbit angle kept). Fit redraws the picture itself.
    pub fn fit_camera(&self) {
        let ui = self.ui();
        let solid = ui.global::<SolidPreviewModel>();
        let _ = Self::wait(15, || solid.get_has_solid());
        pump(300);
        ui.global::<ViewportModel>().invoke_set_view(5);
        pump(800);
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
        self.show_tiers();
        let solved = Self::wait(180, || {
            !editor.get_solve_running()
                && editor.get_facet_count() > 0
                && editor.get_solve_state().as_str() == "solved"
        });
        if !solved {
            return Err(format!(
                "{title:?} is not solved: state {:?}, status {:?}",
                editor.get_solve_state().to_string(),
                editor.get_status_text().to_string()
            ));
        }
        let solid = ui.global::<SolidPreviewModel>();
        let _ = Self::wait(60, || solid.get_has_solid());
        // Framed again now that the solid is the solved design's.
        self.fit_camera();
        // The offer to set the material of the catalogue's refractive index is a banner in the
        // design panel; dismissing it changes nothing in the design.
        editor.invoke_material_suggestion_dismiss();
        pump(600);
        self.ctx.app.clear_notice();
        Ok(())
    }

    /// Selects the tier row called `wanted`; when there is none, the first crown tier (a name
    /// starting with `C`). Returns the name of the tier selected.
    ///
    /// # Errors
    ///
    /// The design has neither.
    pub fn select_tier(&mut self, wanted: &str) -> Result<String, String> {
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
            .or_else(|| names.iter().position(|name| name.starts_with('C')))
            .ok_or_else(|| format!("no tier {wanted} and no crown tier among {names:?}"))?;
        editor.set_selected_tier_index(i32::try_from(position).unwrap_or(-1));
        pump(800);
        let chosen = names.get(position).cloned().unwrap_or_default();
        if chosen != wanted {
            self.note(format!(
                "tier {wanted} does not exist; {chosen} is selected"
            ));
        }
        Ok(chosen)
    }

    /// Shows the picture's view mode `mode` (0 Solid, 1 Path-Traced, 2 Solid + Path-Traced,
    /// 3 Diagram, 4 Ray-Traced, 5 Solid + Ray-Traced) and waits for the Solid or Diagram layer
    /// it draws; a traced picture is waited for with [`Sc::wait_live`].
    pub fn set_view_mode(&self, mode: i32) {
        let ui = self.ui();
        let solid = ui.global::<SolidPreviewModel>();
        solid.set_view_mode(mode);
        pump(300);
        let _ = Self::wait(60, || match mode {
            3 => solid.get_has_diagram(),
            0 | 2 | 5 => solid.get_has_solid(),
            _ => true,
        });
        pump(1000);
    }

    /// Shows inspector tab `tab` (0 Tier, 1 Preform, 2 Optimize, 3 Schedule, 4 History).
    pub fn set_inspector_tab(&self, tab: i32) {
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        editor.set_inspector_collapsed(false);
        editor.set_inspector_tab(tab);
        pump(500);
    }

    /// Collapses the Design and Tiers sections of the Tiers tab so the inspector below them gets
    /// the column's height (at the shots' window size it is otherwise a strip of a few rows).
    pub fn expand_inspector(&self) {
        let ui = self.ui();
        let editor = ui.global::<EditorModel>();
        editor.set_settings_collapsed(true);
        editor.set_tier_table_collapsed(true);
        editor.set_inspector_collapsed(false);
        pump(500);
    }

    /// Makes the picture show the design with the material called `wanted`. Returns the name that
    /// was chosen.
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
        let options: Vec<String> = viewport
            .get_material_options()
            .iter()
            .map(String::from)
            .collect();
        let low = wanted.to_lowercase();
        let index = options
            .iter()
            .position(|name| name.to_lowercase() == low)
            .or_else(|| {
                options
                    .iter()
                    .position(|name| name.to_lowercase().contains(&low))
            })
            .ok_or_else(|| format!("no material called {wanted:?} among {options:?}"))?;
        let name = options.get(index).cloned().unwrap_or_default();
        if viewport.get_view_owner() == 1 {
            let editor = ui.global::<EditorModel>();
            let code = editor.invoke_apply_named_material(name.as_str().into(), 0.0);
            if code != 0 {
                return Err(format!("the design did not take {name} (answer {code})"));
            }
            let _ = Self::wait(30, || !editor.get_solve_running());
            pump(800);
        } else {
            viewport.invoke_library_material_chosen(name.as_str().into());
            pump(300);
            if viewport.get_traced_material_name().as_str() != name {
                viewport.set_selected_material_index(i32::try_from(index).unwrap_or(0));
                pump(300);
            }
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
        pump(600);
        self.ctx.app.clear_notice();
        Ok(design)
    }

    /// Chooses the lighting rig whose name contains `wanted`.
    ///
    /// # Errors
    ///
    /// The app has no such rig.
    pub fn choose_lighting(&self, wanted: &str) -> Result<String, String> {
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        let options: Vec<String> = viewport
            .get_lighting_options()
            .iter()
            .map(String::from)
            .collect();
        let low = wanted.to_lowercase();
        let index = options
            .iter()
            .position(|name| name.to_lowercase().contains(&low))
            .ok_or_else(|| format!("no lighting rig called {wanted:?} among {options:?}"))?;
        let number = i32::try_from(index).unwrap_or(0);
        viewport.set_selected_lighting_index(number);
        viewport.invoke_lighting_changed(number);
        pump(300);
        self.ctx.app.clear_notice();
        Ok(options.get(index).cloned().unwrap_or_default())
    }

    /// The look of the main screen: the ring lights, and a garnet while the picture is a library
    /// row. A design the click has opened keeps its own material: a pick would leave it with
    /// unsaved changes. A part the app does not offer is left out and noted.
    pub fn studio_look(&mut self) {
        let owner = self.ui().global::<ViewportModel>().get_view_owner();
        if owner != 1
            && let Err(reason) = self.choose_material("Grossular")
        {
            self.note(format!("studio look: {reason}"));
        }
        if let Err(reason) = self.choose_lighting("Ring Lights") {
            self.note(format!("studio look: {reason}"));
        }
    }
}
