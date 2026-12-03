//! Staging for tutorial videos: places the app in the right view, library panel state,
//! inspector tab, and camera focus for each step.

use crate::{debug_log, director::Film, pacing, support::app::pump, targets};
use pleochroma_cut::{
    EditorModel, LibraryModel, ManipulateModel, ParametersModel, PathsModel, SolidPreviewModel,
    ViewportModel, harness_support,
};
use pleochroma_editor::guide::{CameraFocus, LibraryPanel, Stage, StageView};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// Mirrored on-screen state tracked by the director across steps.
#[derive(Clone, Debug)]
pub struct StageState {
    pub view: StageView,
    pub library: LibraryPanel,
    pub inspector_tab: Option<i32>,
    pub parameters_tab: Option<String>,
    pub solid_view_mode: Option<i32>,
    pub focus: CameraFocus,
    pub last_fit_radius: Option<f64>,
    pub view_switches: usize,
    pub library_toggles: usize,
    pub camera_moves: usize,
}

impl Default for StageState {
    fn default() -> Self {
        Self {
            view: StageView::Tiers,
            library: LibraryPanel::Shown,
            inspector_tab: None,
            parameters_tab: None,
            solid_view_mode: None,
            focus: CameraFocus::Keep,
            last_fit_radius: None,
            view_switches: 0,
            library_toggles: 0,
            camera_moves: 0,
        }
    }
}

impl Film<'_> {
    /// Applies the wanted stage to the application, filming transitions if `filmed` is true.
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
        let owner = self.ui.global::<ViewportModel>().get_view_owner();
        if owner == 1 || !self.ui.global::<EditorModel>().get_has_design() {
            return Ok(());
        }
        let panel = self.ui.global::<ParametersModel>();
        if !panel.get_open() || panel.get_panel_tab() != 0 {
            self.click_panel_tab("tiers")?;
        }
        let back = targets::run(&self.view(), &targets::Query::LabelStart("Back to "))
            .ok_or_else(|| "the Back button of the view-only tier list is missing".to_owned())?;
        self.click_and_invoke(&back)?;
        pump(60);
        if self.ui.global::<ViewportModel>().get_view_owner() != 1 {
            return Err("the Back button did not hand the picture back to the design".into());
        }
        Ok(())
    }

    fn stage_view(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        self.stage_state.view = self.current_screen_view();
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
        self.stage_state.view = wanted.view;
        self.stage_state.view_switches += 1;
        Ok(())
    }

    fn stage_library(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let library_model = self.ui.global::<LibraryModel>();
        let collapsed = library_model.get_panel_collapsed();
        self.stage_state.library = if collapsed {
            LibraryPanel::Hidden
        } else {
            LibraryPanel::Shown
        };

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
                self.stage_state.library = LibraryPanel::Hidden;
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
                self.stage_state.library = LibraryPanel::Shown;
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
        // `wanted.expand_settings` needs no click: the Tiers tab's Design bar ("Design ... Edit...")
        // is one fixed line with no fold, so it is on screen whenever the Tiers tab is. No guide
        // step stages it any more; the Material control of the new-design walkthrough is on the
        // Stone tab.
        if editor.get_inspector_collapsed() {
            let header = targets::run_label(&self.view(), "INSPECTOR")
                .ok_or("Inspector section header is missing")?;
            self.click_and_invoke(&header)?;
        }
        pump(10);
        Ok(())
    }

    fn stage_inspector_tab(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let Some(t) = wanted.inspector_tab else {
            return Ok(());
        };

        let editor = self.ui.global::<EditorModel>();
        if editor.get_inspector_tab() == t {
            self.stage_state.inspector_tab = Some(t);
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
        self.stage_state.inspector_tab = Some(t);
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
            self.stage_state.parameters_tab = Some(tab.to_owned());
            return Ok(());
        }

        self.click_panel_tab(tab)?;
        if filmed {
            self.rec.hold(pacing::STAGE_HOLD)?;
        }
        self.stage_state.parameters_tab = Some(tab.to_owned());
        Ok(())
    }

    fn stage_solid_view_mode(&mut self, wanted: &Stage, filmed: bool) -> Result<(), String> {
        let Some(m) = wanted.solid_view_mode else {
            return Ok(());
        };

        let solid = self.ui.global::<SolidPreviewModel>();
        if solid.get_view_mode() == m {
            self.stage_state.solid_view_mode = Some(m);
            return Ok(());
        }

        self.film_view_mode(m)?;
        let ui = self.ui;
        let _ = pacing::wait_real(Duration::from_secs(2), || {
            let sp = ui.global::<SolidPreviewModel>();
            if m == 3 {
                sp.get_has_diagram()
            } else {
                sp.get_has_solid()
            }
        });
        pump(30);
        if filmed {
            self.rec.hold(pacing::STAGE_HOLD)?;
        }
        self.stage_state.solid_view_mode = Some(m);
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
            && !(paths.get_preview_alone() && paths.get_previewed() >= 0);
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

    /// The centre of a camera drag of (`dx`, `dy`) over `surface` whose press lands on bare
    /// picture: a press on a facet handle, the crystal axis or a Pick ring grabs that instead of
    /// orbiting, and a press on a toolbar control or the guide panel never reaches the picture.
    /// The surface's centre when it is free, else the nearest free one of a few shifted centres
    /// (both ends inside the surface), else the centre anyway (the readback then reports it).
    fn free_drag_center(&self, surface: &targets::Spot, (dx, dy): (f32, f32)) -> (f32, f32) {
        const MARKER_PAD: f32 = 12.0;
        const SHIFTS: [f32; 7] = [0.0, 70.0, -70.0, 140.0, -140.0, 210.0, -210.0];
        let view = self.view();
        let mut blocked = targets::viewport_obstructions(&view);
        for marker in ["HandleMarker", "AxisMarker", "PickRing"] {
            for element in view
                .root
                .query_descendants()
                .match_inherits(marker)
                .find_all()
            {
                let spot = targets::Spot::of(&element);
                blocked.push(targets::Spot {
                    x: spot.x - MARKER_PAD,
                    y: spot.y - MARKER_PAD,
                    w: MARKER_PAD.mul_add(2.0, spot.w),
                    h: MARKER_PAD.mul_add(2.0, spot.h),
                    handle: None,
                });
            }
        }
        let inside = |(x, y): (f32, f32)| {
            x > surface.x + 8.0
                && x < surface.x + surface.w - 8.0
                && y > surface.y + 8.0
                && y < surface.y + surface.h - 8.0
        };
        let free = |(x, y): (f32, f32)| {
            !blocked
                .iter()
                .any(|s| x >= s.x && x <= s.x + s.w && y >= s.y && y <= s.y + s.h)
        };
        let (cx, cy) = surface.center();
        SHIFTS
            .iter()
            .flat_map(|&sx| SHIFTS.iter().map(move |&sy| (cx + sx, cy + sy)))
            .find(|&(x, y)| {
                let start = (x - dx / 2.0, y - dy / 2.0);
                let end = (x + dx / 2.0, y + dy / 2.0);
                inside(start) && inside(end) && free(start)
            })
            .unwrap_or((cx, cy))
    }

    /// Drags the viewport around `center` by (`dx`, `dy`) logical pixels in twelve moves, the
    /// cursor following when `filmed`.
    fn drag_camera(
        &mut self,
        center: (f32, f32),
        (dx, dy): (f32, f32),
        filmed: bool,
    ) -> Result<(), String> {
        let start = LogicalPosition::new(center.0 - dx / 2.0, center.1 - dy / 2.0);
        let end = LogicalPosition::new(center.0 + dx / 2.0, center.1 + dy / 2.0);
        if filmed {
            self.glide_to((start.x, start.y))?;
        } else {
            self.ui
                .window()
                .dispatch_event(WindowEvent::PointerMoved { position: start });
        }
        let from = (start.x, start.y);
        debug_log::pointer(
            "click",
            self.ui.window(),
            from,
            (0.0, 0.0),
            "press, camera drag",
        );
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerPressed {
                position: start,
                button: PointerEventButton::Left,
            });
        for step in 1..=12_u8 {
            let t = f32::from(step) / 12.0;
            let position = LogicalPosition::new(dx.mul_add(t, start.x), dy.mul_add(t, start.y));
            if filmed {
                self.glide_to((position.x, position.y))?;
            } else {
                self.ui
                    .window()
                    .dispatch_event(WindowEvent::PointerMoved { position });
            }
            pump(5);
        }
        let to = (end.x, end.y);
        debug_log::pointer(
            "click",
            self.ui.window(),
            to,
            (0.0, 0.0),
            "release, camera drag",
        );
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: end,
                button: PointerEventButton::Left,
            });
        Ok(())
    }

    /// Frames the stone according to `wanted_focus`.
    pub fn frame(
        &mut self,
        wanted_focus: CameraFocus,
        force: bool,
        filmed: bool,
    ) -> Result<(), String> {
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
            self.drag_camera(drag_center, (dx, dy), filmed)?;
        }
        let (_, _, after_orbit_dist) = harness_support::camera_pose();
        let fit = harness_support::fit_distance_now() * pacing::FIT_MARGIN;
        let wheel = (fit - after_orbit_dist) / -0.002;
        if wheel.abs() > 0.5 {
            self.ui
                .window()
                .dispatch_event(WindowEvent::PointerScrolled {
                    position: LogicalPosition::new(center.0, center.1),
                    delta_x: 0.0,
                    delta_y: wheel,
                });
            pump(30);
        }
        let (yaw, pitch, distance) = harness_support::camera_pose();
        if (yaw - target_pose.0).abs() > 0.04
            || (pitch - target_pose.1).abs() > 0.04
            || (distance - fit).abs() / fit.max(1e-6) > 0.08
        {
            return Err(format!(
                "camera pointer/wheel framing did not read back target: pose ({yaw:.2},{pitch:.2},{distance:.2}), expected ({:.2},{:.2},{fit:.2})",
                target_pose.0, target_pose.1
            ));
        }
        if filmed {
            self.rec.hold(pacing::STAGE_HOLD)?;
        }

        // Only a successful readback establishes the next step's framing baseline.
        self.stage_state.last_fit_radius = Some(f64::from(fit / pacing::FIT_MARGIN));
        self.stage_state.focus = effective_focus;
        self.stage_state.camera_moves += 1;
        Ok(())
    }
}
