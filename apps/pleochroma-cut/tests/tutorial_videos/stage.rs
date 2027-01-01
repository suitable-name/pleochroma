//! Staging for tutorial videos: places the app in the right view, library panel state,
//! inspector tab, and camera focus for each step.

use crate::{debug_log, director::Film, held_pointer, pacing, support::app::pump, targets};
use pleochroma_cut::{
    EditorModel, LibraryModel, ManipulateModel, ParametersModel, PathsModel, SolidPreviewModel,
    ViewportModel,
    harness_effects::clear_area::{Free, clear_drag},
    harness_routes::clear_area::{self, Markers},
    harness_support,
};
use pleochroma_editor::guide::{CameraFocus, InspectorTab, LibraryPanel, Stage, StageView};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// What the camera was last aimed at, and how often the stage changed (printed at the end).
#[derive(Clone, Debug)]
pub struct StageState {
    pub focus: CameraFocus,
    pub last_fit_radius: Option<f64>,
    pub view_switches: usize,
    pub library_toggles: usize,
    pub camera_moves: usize,
}

impl Default for StageState {
    fn default() -> Self {
        Self {
            focus: CameraFocus::Keep,
            last_fit_radius: None,
            view_switches: 0,
            library_toggles: 0,
            camera_moves: 0,
        }
    }
}

impl Film<'_> {
    /// Applies the wanted stage to the application. The clicks are recorded in any case;
    /// `filmed` adds a hold after each change.
    pub fn stage(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        self.stage_view(wanted, filmed)?;
        self.stage_library(wanted, filmed)?;
        self.stage_editor_sections(wanted)?;
        self.stage_inspector_tab(wanted, filmed)?;
        self.stage_parameters_tab(wanted, filmed)?;
        self.stage_solid_view_mode(wanted, filmed)?;
        Ok(())
    }

    /// Where the window is, in the stage's terms: `Look` while the Design place shows one of the
    /// three look tabs of the side panel, `Tiers` for the rest of the Design place, `Either` on
    /// the other two places.
    fn current_screen_view(&self) -> StageView {
        if self.ui.get_active_tab() != 0 {
            return StageView::Either;
        }
        let panel = self.ui.global::<ParametersModel>();
        if panel.get_open() && panel.get_panel_tab() != 0 {
            StageView::Look
        } else {
            StageView::Tiers
        }
    }

    /// Whether the screen already is what `wanted` asks for. `Tiers` is the Design place with the
    /// Tiers tab open and the picture showing the editor's own design (or no design to show);
    /// `Look` is the Design place with a look tab open.
    fn view_satisfied(&self, wanted: StageView) -> bool {
        match wanted {
            StageView::Either => true,
            StageView::Look => self.current_screen_view() == StageView::Look,
            StageView::Tiers => {
                let owner = self.ui.global::<ViewportModel>().get_view_owner();
                let has_design = self.ui.global::<EditorModel>().get_has_design();
                self.current_screen_view() == StageView::Tiers
                    && self.ui.global::<ParametersModel>().get_open()
                    && (owner == 1 || !has_design)
            }
        }
    }

    /// Presses the side panel's tab control `tab` (`"tiers"`, `"stone"`, `"lighting"`,
    /// `"render_output"`) and requires the panel to be open on it.
    fn click_panel_tab(&mut self, tab: &str) -> Result<(), String> {
        let index: i32 = match tab {
            "tiers" => 0,
            "lighting" => 2,
            "render_output" => 3,
            _ => 1,
        };
        let button = targets::dock_tab_button(&self.view(), tab)
            .ok_or_else(|| format!("the {tab} tab control of the side panel is missing"))?;
        self.click_and_invoke(&button)?;
        pump(30);
        let panel = self.ui.global::<ParametersModel>();
        if !panel.get_open() || panel.get_panel_tab() != index {
            return Err(format!("the side panel tab click did not select {tab:?}"));
        }
        Ok(())
    }

    /// Hands the picture back to the editor's design with the "Back to ..." button of the
    /// view-only tier list. Nothing is clicked when the picture already is the editor's design or
    /// the editor has none.
    fn show_own_design(&mut self) -> Result<(), String> {
        let viewport = self.ui.global::<ViewportModel>();
        let owner = viewport.get_view_owner();
        if owner == 1 || !self.ui.global::<EditorModel>().get_has_design() {
            return Ok(());
        }
        if owner == 0 {
            // A design that was just created can still be solving; its picture becomes the
            // editor's (owner 1) when the first frame lands.
            let ui = self.ui;
            if pacing::wait_real(Duration::from_secs(10), || {
                ui.global::<ViewportModel>().get_view_owner() == 1
            }) {
                return Ok(());
            }
        }
        let panel = self.ui.global::<ParametersModel>();
        if !panel.get_open() || panel.get_panel_tab() != 0 {
            self.click_panel_tab("tiers")?;
        }
        let back = targets::run_label_start_in(&self.view(), "LibraryTiersView", "Back to ")
            .ok_or_else(|| "the Back button of the view-only tier list is missing".to_owned())?;
        self.click_and_invoke(&back)?;
        pump(60);
        if self.ui.global::<ViewportModel>().get_view_owner() != 1 {
            return Err("the Back button did not hand the picture back to the design".into());
        }
        Ok(())
    }

    fn stage_view(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        if self.view_satisfied(wanted.view) {
            return Ok(());
        }

        self.ensure_design_place()?;
        match wanted.view {
            StageView::Tiers => {
                self.show_own_design()?;
                if !self.view_satisfied(StageView::Tiers) {
                    self.click_panel_tab("tiers")?;
                }
            }
            StageView::Look => self.click_panel_tab("stone")?,
            StageView::Either => {}
        }
        if !self.view_satisfied(wanted.view) {
            return Err(format!(
                "the stage view {:?} could not be shown",
                wanted.view
            ));
        }
        if filmed {
            self.rec.hold(pacing::VIEW_SWITCH_HOLD)?;
        }
        self.stage_state.view_switches += 1;
        Ok(())
    }

    fn stage_library(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let library_model = self.ui.global::<LibraryModel>();
        let collapsed = library_model.get_panel_collapsed();

        match wanted.library {
            LibraryPanel::Hidden if !collapsed => {
                let button = targets::hide_library_button(&self.view())
                    .ok_or("Hide Library button is missing")?;
                self.click_and_invoke(&button)?;
                pump(30);
                if !library_model.get_panel_collapsed() {
                    return Err("Hide Library click did not collapse panel".into());
                }
                if filmed {
                    self.rec.hold(pacing::STAGE_HOLD)?;
                }
                self.stage_state.library_toggles += 1;
            }
            LibraryPanel::Shown if collapsed => {
                let button = targets::show_library_button(&self.view())
                    .ok_or("Show Library button is missing")?;
                self.click_and_invoke(&button)?;
                pump(30);
                if library_model.get_panel_collapsed() {
                    return Err("Show Library click did not expand panel".into());
                }
                if filmed {
                    self.rec.hold(pacing::STAGE_HOLD)?;
                }
                self.stage_state.library_toggles += 1;
            }
            _ => {}
        }

        Ok(())
    }

    fn stage_editor_sections(&mut self, wanted: &Stage) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        if wanted.expand_tier_table && editor.get_tier_table_collapsed() {
            let header = targets::run_label_start(&self.view(), "TIERS (")
                .ok_or("Tiers section header is missing")?;
            self.click_and_invoke(&header)?;
        }
        // `wanted.expand_settings` needs no click: the Design bar of the Tiers tab is one fixed
        // line with no fold, so it is on screen whenever the tab is.
        if editor.get_inspector_collapsed() {
            let header = targets::run_label(&self.view(), "INSPECTOR")
                .ok_or("Inspector section header is missing")?;
            self.click_and_invoke(&header)?;
        }
        pump(10);
        Ok(())
    }

    fn stage_inspector_tab(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let Some(t) = wanted.inspector_tab.map(InspectorTab::index) else {
            return Ok(());
        };

        let editor = self.ui.global::<EditorModel>();
        if editor.get_inspector_tab() == t {
            return Ok(());
        }

        let pill =
            targets::inspector_tab_pill(&self.view(), t).ok_or("Inspector tab pill is missing")?;
        self.click_and_invoke(&pill)?;
        pump(30);
        if editor.get_inspector_tab() != t {
            return Err(format!("Inspector tab click did not select {t}"));
        }
        if filmed {
            self.rec.hold(pacing::STAGE_HOLD)?;
        }
        Ok(())
    }

    fn stage_parameters_tab(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let Some(tab) = wanted.parameters_tab else {
            return Ok(());
        };

        // The side panel's tab: 1 Stone, 2 Lighting, 3 Render (`ParametersModel.panel_tab`).
        let tab_idx: i32 = match tab {
            "lighting" => 2,
            "render_output" => 3,
            _ => 1,
        };

        let params = self.ui.global::<ParametersModel>();
        if params.get_open() && params.get_panel_tab() == tab_idx {
            return Ok(());
        }

        self.click_panel_tab(tab)?;
        if filmed {
            self.rec.hold(pacing::STAGE_HOLD)?;
        }
        Ok(())
    }

    fn stage_solid_view_mode(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let Some(m) = wanted.solid_view_mode else {
            return Ok(());
        };

        let solid = self.ui.global::<SolidPreviewModel>();
        if solid.get_view_mode() == m {
            return Ok(());
        }

        self.film_view_mode(m)?;
        let ui = self.ui;
        if !pacing::wait_real(Duration::from_secs(2), || {
            let sp = ui.global::<SolidPreviewModel>();
            if m == 3 {
                sp.get_has_diagram()
            } else {
                sp.get_has_solid()
            }
        }) {
            return Err(format!("the picture of view mode {m} never arrived"));
        }
        pump(30);
        if filmed {
            self.rec.hold(pacing::STAGE_HOLD)?;
        }
        Ok(())
    }

    /// Why the camera must not be dragged right now, as a note key and a sentence; `None` when
    /// the drag is free. In the Diagram view the drag pans its drawing instead of orbiting.
    /// An active manipulation owns the gesture until it is finished. While the Design Paths
    /// gallery covers the 3D view (cover or whole-slot mode, and no lone preview), there is no
    /// drag area to find.
    fn camera_gesture_blocked(&self) -> Option<(&'static str, &'static str)> {
        let solid = self.ui.global::<SolidPreviewModel>();
        let manipulate = self.ui.global::<ManipulateModel>();
        let paths = self.ui.global::<PathsModel>();
        let gallery_covers = matches!(paths.get_mode(), 1 | 2)
            && !paths.get_viewport_alone();
        if !solid.get_has_solid() {
            Some(("no-solid", "there is no solid preview"))
        } else if gallery_covers {
            Some((
                "paths-gallery",
                "the Design Paths gallery covers the 3D view",
            ))
        } else if manipulate.get_dragging() {
            Some(("dragging", "a manipulation drag owns the camera gesture"))
        } else if manipulate.get_slice_mode() {
            Some(("slice-mode", "slice mode owns the camera gesture"))
        } else if solid.get_view_mode() == 3 {
            Some(("diagram", "the Diagram view drag pans its drawing"))
        } else {
            None
        }
    }

    /// The pointer surface that orbits the camera.
    fn camera_surface(&self) -> Result<targets::Spot, String> {
        targets::run(
            &self.view(),
            &targets::Query::Id("SolidViewportView::drag_area"),
        )
        .ok_or_else(|| "the SolidViewport drag area is missing for camera framing".into())
    }

    /// The centre of a camera drag of `by` over `surface` whose press lands on bare picture: a
    /// press on a facet handle, the crystal axis or a Pick ring grabs that instead of orbiting,
    /// and a press on a toolbar control or the guide panel never reaches the picture. First a
    /// path that is free all the way, then a free start (a staging turn can be longer than any
    /// free path), else the surface's centre (the readback then reports it).
    fn free_drag_center(&self, surface: &targets::Spot, by: (f32, f32)) -> (f32, f32) {
        let Ok(blocked) = clear_area::picture_covers(self.ui, Markers::Count) else {
            return surface.center();
        };
        let area = surface.rect();
        clear_drag(area, &blocked, by, Free::Path)
            .or_else(|| clear_drag(area, &blocked, by, Free::Start))
            .map_or_else(
                || surface.center(),
                |(x, y)| (by.0.mul_add(0.5, x), by.1.mul_add(0.5, y)),
            )
    }

    /// Drags the viewport around `center` by (`dx`, `dy`) logical pixels in one movement.
    fn drag_camera(&mut self, center: (f32, f32), (dx, dy): (f32, f32)) -> Result<(), String> {
        let start = LogicalPosition::new(center.0 - dx / 2.0, center.1 - dy / 2.0);
        let end = LogicalPosition::new(center.0 + dx / 2.0, center.1 + dy / 2.0);
        self.uncover((start.x, start.y))?;
        self.uncover((end.x, end.y))?;
        // Making room for the end must not have put the window back over the start.
        if self.covered((start.x, start.y)) {
            return Err("the attached window cannot leave both ends of the drag free".into());
        }
        self.glide_to((start.x, start.y))?;
        let from = (start.x, start.y);
        // A failed glide between press and release must not leave the
        // button held for the next action, so the release runs whatever the moves did.
        held_pointer::held(
            self,
            |film: &mut Self| {
                debug_log::pointer(
                    "click",
                    film.ui.window(),
                    from,
                    (0.0, 0.0),
                    "press, camera drag",
                );
                film.ui
                    .window()
                    .dispatch_event(WindowEvent::PointerPressed {
                        position: start,
                        button: PointerEventButton::Left,
                    });
            },
            |film: &mut Self| film.drag_along(None, from, (end.x, end.y)),
            |film: &mut Self| {
                // A drag that failed on the way is let go where the cursor is.
                let position = LogicalPosition::new(film.cursor.0, film.cursor.1);
                debug_log::pointer(
                    "click",
                    film.ui.window(),
                    film.cursor,
                    (0.0, 0.0),
                    "release, camera drag",
                );
                film.ui
                    .window()
                    .dispatch_event(WindowEvent::PointerReleased {
                        position,
                        button: PointerEventButton::Left,
                    });
            },
        )
    }

    /// Waits until the overlays over the viewport stop changing, so a banner or the figures
    /// card raised by the solve that just landed is part of the framing the camera aims at.
    fn settle_framing(&self) {
        let ui = self.ui;
        let covers = || {
            let solid = ui.global::<SolidPreviewModel>();
            (
                solid.get_frame_top_cover().to_bits(),
                solid.get_frame_bottom_cover().to_bits(),
                solid.get_viewport_width().to_bits(),
                solid.get_viewport_height().to_bits(),
                solid.get_view_mode(),
            )
        };
        let mut last = covers();
        let mut still = 0_u8;
        let _ = pacing::wait_real(Duration::from_millis(150), || {
            let now = covers();
            if now == last {
                still = still.saturating_add(1);
            } else {
                last = now;
                still = 0;
            }
            still >= 2
        });
    }

    /// Turns the wheel over the viewport point `center` until the stone fits, and returns the
    /// camera distance the wheel was aimed at.
    fn wheel_zoom_to_fit(&mut self, center: (f32, f32)) -> Result<f32, String> {
        let (_, _, after_orbit_dist) = harness_support::camera_pose();
        let mut fit = harness_support::fit_distance_now() * pacing::FIT_MARGIN;
        let mut wheel = crate::settle_rules::wheel_to_fit(after_orbit_dist, fit);
        if wheel.abs() > 0.5 {
            self.uncover(center)?;
            let position = LogicalPosition::new(center.0, center.1);
            self.glide_to((center.0, center.1))?;
            // The wheel goes to the viewport's pointer surface only while the pointer is over it:
            // a debug glide may not send a move of its own, so the pointer move is always sent.
            self.ui
                .window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            pump(10);
            // A banner or the figures card can mount while the pointer settles over the viewport,
            // changing the free band; compute the wheel against the layout that receives it.
            let (_, _, after_orbit_dist) = harness_support::camera_pose();
            fit = harness_support::fit_distance_now() * pacing::FIT_MARGIN;
            wheel = crate::settle_rules::wheel_to_fit(after_orbit_dist, fit);
            if wheel.abs() > 0.5 {
                debug_log::pointer(
                    "wheel",
                    self.ui.window(),
                    (center.0, center.1),
                    (0.0, 0.0),
                    &format!("camera zoom delta {wheel:.1}"),
                );
                self.ui
                    .window()
                    .dispatch_event(WindowEvent::PointerScrolled {
                        position,
                        delta_x: 0.0,
                        delta_y: wheel,
                    });
                pump(30);
            }
        }
        Ok(fit)
    }

    /// Frames the stone according to `wanted_focus`.
    pub fn frame(&mut self, wanted_focus: CameraFocus, force: bool) -> Result<(), String> {
        let effective_focus = if wanted_focus != CameraFocus::Keep {
            wanted_focus
        } else if self.stage_state.focus != CameraFocus::Keep {
            self.stage_state.focus
        } else {
            CameraFocus::Whole
        };
        let focus_changed =
            wanted_focus != CameraFocus::Keep && wanted_focus != self.stage_state.focus;

        // has_solid can still describe the startup placeholder. The empty-state cards cover it
        // until a tutorial actually creates or loads its design. Never drag those cards or
        // remember a fit for that placeholder.
        let editor = self.ui.global::<EditorModel>();
        let viewport = self.ui.global::<ViewportModel>();
        let has_design_picture = if self.ui.get_active_tab() != 0 {
            false
        } else {
            match viewport.get_view_owner() {
                1 => editor.get_has_design(),
                2 => self.ui.global::<LibraryModel>().get_selected_entry_id() >= 0,
                _ => false,
            }
        };
        if !has_design_picture {
            self.note_once(
                "frame-skipped:no-design-picture",
                "camera framing skipped: no design picture is on screen yet".to_owned(),
            );
            return Ok(());
        }

        if let Some((key, why)) = self.camera_gesture_blocked() {
            self.note_once(
                &format!("frame-skipped:{key}"),
                format!("camera framing skipped: {why}"),
            );
            return Ok(());
        }
        self.settle_framing();
        let spot = self.camera_surface()?;

        let (start_yaw, start_pitch, start_dist) = harness_support::camera_pose();
        let target_pose = effective_focus.pose().unwrap_or((start_yaw, start_pitch));

        let target_dist = harness_support::fit_distance_now() * pacing::FIT_MARGIN;

        // Skip when the focus is unchanged and the radius moved by at most 3 %.
        if !force
            && !focus_changed
            && let Some(last_dist) = self.stage_state.last_fit_radius
        {
            let delta = (f64::from(target_dist / pacing::FIT_MARGIN) - last_dist).abs()
                / last_dist.max(1e-6);
            if delta <= pacing::REFIT_THRESHOLD {
                return Ok(());
            }
        }

        let already_there = (target_pose.0 - start_yaw).abs() < 1e-3
            && (target_pose.1 - start_pitch).abs() < 1e-3
            && (target_dist - start_dist).abs() / start_dist.max(1e-6) < 1e-3;
        if !force && already_there {
            self.stage_state.last_fit_radius = Some(f64::from(target_dist / pacing::FIT_MARGIN));
            self.stage_state.focus = effective_focus;
            return Ok(());
        }

        // The viewport orbits at a fixed 0.008 radians per pixel (`pleochroma-solid`,
        // `preview/camera.rs`), so the drag length is the pose difference divided by that rate.
        let center = spot.center();
        let dx = -(target_pose.0 - start_yaw) / 0.008;
        let dy = (target_pose.1 - start_pitch) / 0.008;
        if dx.abs() > 0.2 || dy.abs() > 0.2 {
            let drag_center = self.free_drag_center(&spot, (dx, dy));
            self.drag_camera(drag_center, (dx, dy))?;
        }
        let fit = self.wheel_zoom_to_fit(center)?;
        let (yaw, pitch, distance) = harness_support::camera_pose();
        if !crate::settle_rules::framing_reached((yaw, pitch, distance), target_pose, fit) {
            return Err(format!(
                "camera pointer/wheel framing did not read back target: pose ({yaw:.2},{pitch:.2},{distance:.2}), expected ({:.2},{:.2},{fit:.2})",
                target_pose.0, target_pose.1
            ));
        }
        self.rec.hold(pacing::STAGE_HOLD)?;

        // Only a successful readback establishes the next step's framing baseline.
        self.stage_state.last_fit_radius = Some(f64::from(fit / pacing::FIT_MARGIN));
        self.stage_state.focus = effective_focus;
        self.stage_state.camera_moves += 1;
        Ok(())
    }
}
