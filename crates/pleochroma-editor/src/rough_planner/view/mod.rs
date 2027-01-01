//! The Rough Planner's 3D view core, shared by the desktop window and the browser screen.
//!
//! - [`axis_gizmo`]: the Crystal Axis line over the rough and the ray test that enters it.
//! - [`camera`]: the camera steps per key, the standard poses, the half-size rule while
//!   dragging, the click rules and the double-click reset.
//! - [`compose`]: putting the passes of a frame together on plain RGBA buffers.
//! - [`design_info`]: the placement and width of a planned stone's design.
//! - [`design_mesh`]: a design's mesh in the caliper frame, from its facet planes.
//! - [`picking`]: edge and corner picking on the rough block.
//! - [`pointer_look`]: what a tool's answer about the pointer asks the view to show.
//! - [`renderer`]: the frame renderer that draws on the calling thread and returns plain
//!   RGBA frames with their pick buffers.
//! - [`scene`]: the model and fit scenes the renderer draws, in world units.
//!
//! Nothing here reads a clock, starts a thread or touches a database: each front end keeps
//! its own scheduling (the desktop keeps its worker threads, the browser its timers and
//! worker).

pub mod axis_gizmo;
pub mod camera;
pub mod compose;
pub mod design_info;
pub mod design_mesh;
pub mod picking;
pub mod pointer_look;
pub mod renderer;
pub mod scene;

#[cfg(test)]
mod tests;
