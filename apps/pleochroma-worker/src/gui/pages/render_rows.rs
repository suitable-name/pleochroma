//! The words and rows of the Render computers page.
//!
//! Pure functions from a coordinator status to
//! what the page shows (the own lane's state line, the capacity line, the rows of the joined and
//! the allowed render computers). Nothing here touches the window or reads a clock.

use crate::{
    control::backend::{CoordinatorStatus, Fingerprint, PeerRole},
    gui::{
        app::{RcAllowedRow, RcConnectedRow},
        pages::overview::{kind_label, render_device, uses_this_computer},
        util::text::{ago, connected_text},
    },
};
use pleochroma_net::admin::status::{
    CapacitySummary, RenderComputerStatus, RenderHardware, RenderMode,
};

/// The number of logical processors as the thread steppers' top (1 to 1024; 16 when unknown),
/// the one reading both render pages use.
pub(super) fn logical_threads() -> i32 {
    let threads = std::thread::available_parallelism()
        .map_or(16, std::num::NonZeroUsize::get)
        .clamp(1, 1024);
    i32::try_from(threads).unwrap_or(16)
}

/// 0 GPU + CPU, 1 GPU only, 2 CPU only: the order of the page's segments.
pub(super) const fn mode_index(mode: RenderMode) -> i32 {
    match mode {
        RenderMode::GpuAndCpu => 0,
        RenderMode::GpuOnly => 1,
        RenderMode::CpuOnly => 2,
    }
}

/// The inverse of [`mode_index`]; anything unknown means GPU + CPU.
pub(super) const fn mode_from_index(index: i32) -> RenderMode {
    match index {
        1 => RenderMode::GpuOnly,
        2 => RenderMode::CpuOnly,
        _ => RenderMode::GpuAndCpu,
    }
}

/// The own lane's state: the dot level (0 idle, 1 busy, 3 off) and its words. While a viewer's
/// render uses this computer it names the device and the kind ("Rendering · Phone 1 ·
/// Live view", plus "and 1 more" for further renders); while the graphics card builds its shader
/// cache it says so.
pub(super) fn own_state(status: &CoordinatorStatus) -> (i32, String) {
    let own = &status.own_render;
    let mut rendering = status
        .renders
        .iter()
        .filter(|render| uses_this_computer(render));
    if !own.enabled {
        (3, "Off".to_string())
    } else if !status.state.is_running() {
        (3, "Stopped".to_string())
    } else if let Some(first) = rendering.next() {
        let more = match rendering.count() {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        (
            1,
            format!(
                "Rendering \u{b7} {} \u{b7} {}{more}",
                render_device(first),
                kind_label(first.kind)
            ),
        )
    } else if crate::gui::shader_cache::building(status) {
        (1, "Building shader cache".to_string())
    } else if own.busy {
        (1, "Busy".to_string())
    } else {
        (0, "Idle".to_string())
    }
}

/// "2 GPUs · 40 threads · up to 7680 × 4320"; empty when there is nothing to total.
pub(super) fn capacity_text(capacity: &CapacitySummary) -> String {
    let mut parts = Vec::new();
    if capacity.gpus > 0 {
        parts.push(format!(
            "{} {}",
            capacity.gpus,
            if capacity.gpus == 1 { "GPU" } else { "GPUs" }
        ));
    }
    if capacity.threads > 0 {
        parts.push(format!(
            "{} {}",
            capacity.threads,
            if capacity.threads == 1 {
                "thread"
            } else {
                "threads"
            }
        ));
    }
    if capacity.max_width > 0 && capacity.max_height > 0 {
        parts.push(format!(
            "up to {} \u{d7} {}",
            capacity.max_width, capacity.max_height
        ));
    }
    parts.join(" \u{b7} ")
}

/// The joined render computers (the own lane is the card above the table).
pub(super) fn connected_rows(status: &CoordinatorStatus, now: u64) -> Vec<RcConnectedRow> {
    status
        .render_computers
        .iter()
        .filter(|computer| !computer.own_lane)
        .map(|computer| connected_row(computer, now))
        .collect()
}

/// The certificate fingerprint of the joined render computer whose row carries `id`: what an
/// admin command names it by (a label is not unique). `None` for an unknown row or one
/// without a usable fingerprint (this computer's own lane has none).
pub(super) fn fingerprint_of_row(status: &CoordinatorStatus, id: u32) -> Option<Fingerprint> {
    status
        .render_computers
        .iter()
        .find(|computer| !computer.own_lane && computer.id.0 == id)
        .and_then(|computer| pleochroma_net::tls::fingerprint_from_hex(&computer.fingerprint))
}

/// What a row of the joined table says about a computer that runs the same version from
/// another source tree.
const SOURCE_DIFFERS_TEXT: &str = "same version, different source";

/// One row of the joined table.
fn connected_row(computer: &RenderComputerStatus, now: u64) -> RcConnectedRow {
    let hardware = if computer.hardware_name.is_empty() {
        let word = match computer.hardware {
            RenderHardware::Gpu => "Graphics card",
            RenderHardware::Cpu => "Processor",
            RenderHardware::GpuAndCpu => "Graphics card and processor",
        };
        word.to_string()
    } else {
        computer.hardware_name.clone()
    };
    let busy = computer.busy > 0;
    let state_sub = if !computer.activity.is_empty() {
        computer.activity.clone()
    } else if computer.slots > 0 {
        format!(
            "{} of {} {} busy",
            computer.busy,
            computer.slots,
            plural(computer.slots, "slot", "slots")
        )
    } else {
        String::new()
    };
    let state_sub = if computer.source_differs {
        if state_sub.is_empty() {
            SOURCE_DIFFERS_TEXT.to_string()
        } else {
            format!("{state_sub} \u{b7} {SOURCE_DIFFERS_TEXT}")
        }
    } else {
        state_sub
    };
    RcConnectedRow {
        id: i32::try_from(computer.id.0).unwrap_or(i32::MAX),
        name: computer.name.as_str().into(),
        kind: if computer.platform.is_empty() {
            "Render computer".into()
        } else {
            computer.platform.as_str().into()
        },
        hardware: hardware.into(),
        hardware_sub: format!(
            "{} {} \u{b7} {} {}",
            computer.threads,
            plural(computer.threads, "thread", "threads"),
            computer.slots,
            plural(computer.slots, "slot", "slots")
        )
        .into(),
        busy,
        state: if busy { "Busy" } else { "Idle" }.into(),
        state_sub: state_sub.into(),
        since: connected_text(computer.connected_since, now).into(),
        rate: match computer.rate {
            Some(rate) if rate > 0.0 => format!("{rate:.1} samples per second"),
            _ => String::new(),
        }
        .into(),
        addr: computer.address.clone().unwrap_or_default().into(),
    }
}

/// The render computers on the allowlist, joined or not.
pub(super) fn allowed_rows(status: &CoordinatorStatus, now: u64) -> Vec<RcAllowedRow> {
    status
        .devices
        .iter()
        .filter(|device| device.role == PeerRole::Worker)
        .map(|device| RcAllowedRow {
            name: device.name.as_str().into(),
            kind: if device.platform.is_empty() {
                "Render computer".into()
            } else {
                device.platform.as_str().into()
            },
            added: device
                .added
                .map_or_default(|added| format!("Added {}", ago(now.saturating_sub(added))))
                .into(),
            online: device.online,
            state: if device.online { "Online" } else { "Offline" }.into(),
            state_sub: if device.online {
                "Allowed to take jobs"
            } else {
                "Will join when it starts"
            }
            .into(),
            seen: if device.online {
                "Now".to_string()
            } else {
                device.last_seen.map_or_else(
                    || "Never connected".to_string(),
                    |seen| format!("Last seen {}", ago(now.saturating_sub(seen))),
                )
            }
            .into(),
            addr: device.address.clone().unwrap_or_default().into(),
            fingerprint: device.fingerprint.as_str().into(),
            fingerprint_short: device.fingerprint_short.as_str().into(),
        })
        .collect()
}

/// `one` for 1, `many` otherwise.
const fn plural(count: u32, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::backend::CoordinatorState;
    use pleochroma_net::admin::status::{
        ActiveRender, DeviceStatus, RenderKind, RouteKind, WorkerId,
    };

    /// Two computers that share a name: a row's id leads to the fingerprint of that very
    /// computer, so Disconnect reaches only the addressed one.
    #[test]
    fn disconnect_addresses_the_row_by_its_own_fingerprint() {
        let mut status = status();
        let mut first = rig(false);
        first.id = WorkerId(3);
        first.fingerprint = "aa".repeat(32);
        let mut second = rig(false);
        second.id = WorkerId(4);
        second.fingerprint = "bb".repeat(32);
        let mut own = rig(true);
        own.id = WorkerId(0);
        own.fingerprint = String::new();
        status.render_computers = vec![own, first, second];
        assert_eq!(
            status.render_computers[1].name, status.render_computers[2].name,
            "one name for both"
        );
        assert_eq!(fingerprint_of_row(&status, 3), Some([0xaa; 32]));
        assert_eq!(fingerprint_of_row(&status, 4), Some([0xbb; 32]));
        assert_eq!(fingerprint_of_row(&status, 0), None, "the own lane");
        assert_eq!(fingerprint_of_row(&status, 9), None, "an unknown row");
    }

    fn status() -> CoordinatorStatus {
        CoordinatorStatus::minimal("Studio PC", "0.12.0", 49, CoordinatorState::Running)
    }

    fn rig(own_lane: bool) -> RenderComputerStatus {
        RenderComputerStatus {
            id: WorkerId(3),
            name: "garage-rig".to_string(),
            fingerprint: "cd".repeat(32),
            own_lane,
            hardware: RenderHardware::Gpu,
            hardware_name: "RTX 4070".to_string(),
            threads: 24,
            slots: 2,
            busy: 1,
            rate: Some(12.5),
            platform: "Worker \u{b7} Windows".to_string(),
            connected_since: Some(1_000),
            activity: String::new(),
            address: Some("192.168.178.40".to_string()),
            source_differs: false,
        }
    }

    /// The one thread reading both render pages share stays inside the steppers.
    #[test]
    fn the_thread_count_is_between_one_and_the_stepper_top() {
        assert!((1..=1024).contains(&logical_threads()));
    }

    #[test]
    fn modes_round_trip_through_the_segment_index() {
        for mode in [
            RenderMode::GpuAndCpu,
            RenderMode::GpuOnly,
            RenderMode::CpuOnly,
        ] {
            assert_eq!(mode_from_index(mode_index(mode)), mode);
        }
        assert_eq!(mode_from_index(9), RenderMode::GpuAndCpu);
    }

    #[test]
    fn capacity_reads_in_plain_words() {
        assert_eq!(capacity_text(&CapacitySummary::default()), "");
        let capacity = CapacitySummary {
            gpus: 2,
            threads: 40,
            max_width: 7680,
            max_height: 4320,
        };
        assert_eq!(
            capacity_text(&capacity),
            "2 GPUs \u{b7} 40 threads \u{b7} up to 7680 \u{d7} 4320"
        );
        let one = CapacitySummary {
            gpus: 1,
            threads: 1,
            ..CapacitySummary::default()
        };
        assert_eq!(capacity_text(&one), "1 GPU \u{b7} 1 thread");
    }

    #[test]
    fn the_own_lane_is_the_card_not_a_row() {
        let mut status = status();
        status.render_computers.push(rig(true));
        status.render_computers.push(rig(false));
        assert_eq!(connected_rows(&status, 1_000).len(), 1);
    }

    #[test]
    fn a_joined_row_says_what_it_offers_and_does() {
        let row = connected_row(&rig(false), 1_000 + 12 * 60);
        assert_eq!(row.id, 3);
        assert_eq!(row.hardware.as_str(), "RTX 4070");
        assert_eq!(row.hardware_sub.as_str(), "24 threads \u{b7} 2 slots");
        assert!(row.busy);
        assert_eq!(row.state.as_str(), "Busy");
        assert_eq!(row.state_sub.as_str(), "1 of 2 slots busy");
        assert_eq!(row.since.as_str(), "Connected for 12 min");
        assert_eq!(row.rate.as_str(), "12.5 samples per second");
    }

    #[test]
    fn a_joined_row_names_a_different_source_tree() {
        let mut computer = rig(false);
        computer.source_differs = true;
        let row = connected_row(&computer, 1_000 + 12 * 60);
        assert_eq!(
            row.state_sub.as_str(),
            "1 of 2 slots busy \u{b7} same version, different source"
        );
        computer.activity.clear();
        computer.slots = 0;
        let row = connected_row(&computer, 1_000);
        assert_eq!(row.state_sub.as_str(), "same version, different source");
    }

    #[test]
    fn allowed_rows_are_the_worker_allowlist() {
        let mut status = status();
        let mut attic = DeviceStatus::new("Attic PC", "ef".repeat(32), PeerRole::Worker);
        let now = 1_000_000_u64;
        attic.last_seen = Some(now - 2 * 3600);
        attic.added = Some(now - 3 * 86_400);
        status.devices.push(attic);
        status.devices.push(DeviceStatus::new(
            "Phone",
            "ab".repeat(32),
            PeerRole::Viewer,
        ));
        let rows = allowed_rows(&status, now);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seen.as_str(), "Last seen 2 h ago");
        assert_eq!(rows[0].added.as_str(), "Added 3 days ago");
        assert_eq!(rows[0].state.as_str(), "Offline");
    }

    /// An allowed row carries the full fingerprint that Rename and Remove access
    /// address the computer by, and the short one the confirmation shows.
    #[test]
    fn an_allowed_row_carries_the_fingerprint_rename_and_remove_use() {
        let mut status = status();
        let attic = DeviceStatus::new("Attic PC", "ef".repeat(32), PeerRole::Worker);
        let short = attic.fingerprint_short.clone();
        status.devices.push(attic);
        let rows = allowed_rows(&status, 1_000);
        assert_eq!(rows[0].fingerprint.as_str(), "ef".repeat(32));
        assert_eq!(rows[0].fingerprint_short.as_str(), short);
        assert_ne!(short.as_str(), "");
    }

    #[test]
    fn own_lane_state_follows_switch_and_coordinator() {
        let mut status = status();
        assert_eq!(own_state(&status), (3, "Off".to_string()));
        status.own_render.enabled = true;
        assert_eq!(own_state(&status), (0, "Idle".to_string()));
        status.own_render.busy = true;
        assert_eq!(own_state(&status), (1, "Busy".to_string()));
        status.shader_cache.state = pleochroma_net::admin::status::ShaderCacheState::Running;
        status.shader_cache.fresh = true;
        assert_eq!(own_state(&status), (1, "Building shader cache".to_string()));
        status.state = CoordinatorState::Stopped;
        assert_eq!(own_state(&status), (3, "Stopped".to_string()));
    }

    /// The test's renders say which computers trace them by `route_kind`, the fact the page
    /// reads; the old fixture gave every render `ThisComputer` whatever its route text said,
    /// so the render of "1 render computer" counted as this computer's (the code was right, the
    /// fixture was stale since the status carries `route_kind`).
    #[test]
    fn own_lane_names_the_render_that_uses_it() {
        let render =
            |device: &str, kind: RenderKind, route: &str, route_kind: RouteKind| ActiveRender {
                id: 1,
                device: device.to_string(),
                fingerprint: String::new(),
                kind,
                engine: String::new(),
                width: 640,
                height: 480,
                samples_done: 0,
                samples_target: None,
                started_unix: 1,
                route: route.to_string(),
                route_kind,
                rate_mps: None,
                preparing: None,
            };
        let mut status = status();
        status.own_render.enabled = true;
        status.renders.push(render(
            "Phone 2",
            RenderKind::Live,
            "1 render computer",
            RouteKind::RenderComputers,
        ));
        assert_eq!(own_state(&status), (0, "Idle".to_string()));
        status.renders.push(render(
            "Phone 1",
            RenderKind::FinalImage,
            "This computer + 1 render computer",
            RouteKind::ThisComputerAndRenderComputers,
        ));
        assert_eq!(
            own_state(&status),
            (
                1,
                "Rendering \u{b7} Phone 1 \u{b7} Final picture".to_string()
            )
        );
        status.renders.push(render(
            "Tablet",
            RenderKind::Live,
            "This computer",
            RouteKind::ThisComputer,
        ));
        assert_eq!(
            own_state(&status).1,
            "Rendering \u{b7} Phone 1 \u{b7} Final picture and 1 more"
        );
    }
}
