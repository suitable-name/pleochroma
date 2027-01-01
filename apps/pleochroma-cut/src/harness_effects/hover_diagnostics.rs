//! How the hover probes and applied frames explain what a viewport saw.

/// What a hover callback saw.
#[derive(Debug, Clone)]
pub struct HoverProbe {
    pub logical_x: f32,
    pub logical_y: f32,
    pub scale: f32,
    pub pick_dimensions: Option<(u32, u32)>,
    pub facet_id: Option<u32>,
    pub label_count: Option<usize>,
    pub resolved_label: Option<String>,
}

/// One numbered probe of a viewport.
#[derive(Debug, Clone)]
pub struct HoverObservation {
    pub sequence: u64,
    pub probe: HoverProbe,
}

/// What the Solid sink knew about one frame it was handed.
#[derive(Debug, Clone, Copy)]
pub struct FrameFacts {
    pub generation: u64,
    /// `true` for a `Planned` frame, `false` for a camera/overlay redraw (`Reproject`,
    /// `UpdateFacetOverlay`).
    pub planned: bool,
    /// Whether the frame carried solved masts.
    pub has_masts: bool,
    /// Entries in the frame's hover-label table.
    pub hover_len: usize,
    /// Planes of the stone the frame drew.
    pub plane_count: usize,
    /// Whether the frame carried a Diagram image (it was drawn at view mode 3 from a closed
    /// stone).
    pub has_diagram: bool,
}

/// One step of the plan -> render -> sink path the label table travels.
#[derive(Debug, Clone, Copy)]
pub enum FrameEvent {
    /// A `Planned` request was handed to the render gate.
    PlannedSubmitted,
    /// A `Planned` request still waiting in the render gate was replaced by a
    /// `Reproject`/overlay request before the render worker took it: it never renders.
    PlannedOverwritten,
    /// The plan worker discarded a job below the generation floor.
    PlanDroppedByFloor,
    /// The sink dropped a planned frame as older than the one already shown.
    PlannedSuperseded(FrameFacts),
    /// The sink applied a frame.
    Applied(FrameFacts),
}

impl FrameEvent {
    /// Distinguishes a frame applied by the window from a superseded planned frame.
    pub(crate) const fn of_frame(facts: FrameFacts, dropped: bool) -> Self {
        if dropped {
            Self::PlannedSuperseded(facts)
        } else {
            Self::Applied(facts)
        }
    }
}

/// Counts of the events above, cumulative for the process (not cleared with the hover
/// observations: the frames that matter happen before the first hover).
#[derive(Debug, Clone, Default)]
pub struct FrameDiagnostics {
    pub planned_submitted: u64,
    pub planned_overwritten: u64,
    pub plans_dropped_by_floor: u64,
    pub planned_superseded: u64,
    pub planned_applied: u64,
    pub planned_without_masts: u64,
    pub other_applied: u64,
    /// Non-planned frames that arrived with an empty label table right after a frame
    /// that had labels.
    pub label_resets: u64,
    pub last_planned: Option<FrameFacts>,
    pub last_other: Option<FrameFacts>,
    pub last_reset: Option<FrameFacts>,
    last_hover_len: usize,
}

impl FrameDiagnostics {
    /// Accounts for one event observed by the window.
    pub(crate) const fn record(&mut self, event: FrameEvent) {
        match event {
            FrameEvent::PlannedSubmitted => self.planned_submitted += 1,
            FrameEvent::PlannedOverwritten => self.planned_overwritten += 1,
            FrameEvent::PlanDroppedByFloor => self.plans_dropped_by_floor += 1,
            FrameEvent::PlannedSuperseded(_) => self.planned_superseded += 1,
            FrameEvent::Applied(facts) => {
                if facts.planned {
                    self.planned_applied += 1;
                    if !facts.has_masts {
                        self.planned_without_masts += 1;
                    }
                    self.last_planned = Some(facts);
                } else {
                    self.other_applied += 1;
                    self.last_other = Some(facts);
                    if self.last_hover_len > 0 && facts.hover_len == 0 {
                        self.label_resets += 1;
                        self.last_reset = Some(facts);
                    }
                }
                self.last_hover_len = facts.hover_len;
            }
        }
    }

    /// Drops the last planned frame when a new window opens, keeping the process counts.
    pub(crate) const fn clear_last_planned(&mut self) {
        self.last_planned = None;
    }

    #[must_use]
    pub fn describe(&self) -> String {
        let facts = |label: &str, facts: Option<FrameFacts>| {
            facts.map_or_else(
                || format!("{label}: none"),
                |f| {
                    format!(
                        "{label}: generation {}, labels {}, planes {}, masts {}, diagram {}",
                        f.generation, f.hover_len, f.plane_count, f.has_masts, f.has_diagram
                    )
                },
            )
        };
        format!(
            "; frames: planned submitted {} (replaced in the render gate by a non-planned request {}, dropped by the generation floor {}, superseded in the sink {}), planned applied {} ({} without masts), non-planned applied {}, label resets by a non-planned frame {}; {}; {}; {}",
            self.planned_submitted,
            self.planned_overwritten,
            self.plans_dropped_by_floor,
            self.planned_superseded,
            self.planned_applied,
            self.planned_without_masts,
            self.other_applied,
            self.label_resets,
            facts("last planned", self.last_planned),
            facts("last non-planned", self.last_other),
            facts("last reset", self.last_reset),
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct HoverDiagnosticSnapshot {
    pub solid_invocations: u64,
    pub diagram_invocations: u64,
    pub solid: Option<HoverObservation>,
    pub diagram: Option<HoverObservation>,
    pub frames: FrameDiagnostics,
}

impl HoverDiagnosticSnapshot {
    /// One line that tells why a hover sweep found nothing: whether the callback ran at all,
    /// whether a pick buffer and label table existed, and where the last probe landed.
    #[must_use]
    pub fn describe_solid(&self) -> String {
        let Some(last) = &self.solid else {
            return format!(
                "the Solid hover callback never ran (invocations={}, diagram={}): pointer moves did not reach the viewport",
                self.solid_invocations, self.diagram_invocations
            );
        };
        Self::describe("Solid", self.solid_invocations, &last.probe) + &self.frames.describe()
    }

    /// The Diagram counterpart of [`Self::describe_solid`]: whether the Diagram's hover
    /// callback ran, against which pick buffer and label table, and how many frames of the
    /// process carried a Diagram at all. A sweep that finds no facet in the Diagram says here
    /// whether the pick table was missing (no Diagram frame ever landed), empty, or simply
    /// never under the pointer.
    #[must_use]
    pub fn describe_diagram(&self) -> String {
        let Some(last) = &self.diagram else {
            return format!(
                "; the Diagram hover callback never ran (invocations={})",
                self.diagram_invocations
            );
        };
        format!(
            "; {}",
            Self::describe("Diagram", self.diagram_invocations, &last.probe)
        )
    }

    /// "Solid hover callback ran 3 times; last at ...": the last probe of one view in one line.
    fn describe(view: &str, invocations: u64, probe: &HoverProbe) -> String {
        format!(
            "{view} hover callback ran {invocations} times; last at ({:.0}, {:.0}) scale {}: pick buffer {}, labels {}, facet {}, label {:?}{}",
            probe.logical_x,
            probe.logical_y,
            probe.scale,
            probe
                .pick_dimensions
                .map_or_else(|| "none".to_owned(), |(w, h)| format!("{w}x{h}")),
            probe
                .label_count
                .map_or_else(|| "none".to_owned(), |count| count.to_string()),
            probe
                .facet_id
                .map_or_else(|| "none".to_owned(), |id| id.to_string()),
            probe.resolved_label,
            table_mismatch(probe),
        )
    }
}

/// Names a disagreement between the pick buffer and the label table of one probe:
/// the facet id the pick buffer returned (the highest id the probe saw) against the number
/// of labels the table holds. An empty table next to a pick buffer means the pick came from
/// a camera/stone redraw (`RedrawRequest::Reproject`) of a stone no planned frame has
/// labelled yet; a non-empty table shorter than the id means the two describe different
/// stones. Empty when they agree or when either side was not observed.
fn table_mismatch(probe: &HoverProbe) -> String {
    let (Some(facet), Some(labels)) = (probe.facet_id, probe.label_count) else {
        return String::new();
    };
    let label_count = u64::try_from(labels).unwrap_or(u64::MAX);
    if label_count == 0 {
        format!(
            "; MISMATCH: pick id {facet} but the label table is empty (the stone on screen was redrawn without a planned frame, so no facet has a name)"
        )
    } else if u64::from(facet) >= label_count {
        format!(
            "; MISMATCH: pick id {facet} is outside the {labels}-entry label table (pick buffer and labels describe different stones)"
        )
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(facet_id: Option<u32>, label_count: Option<usize>) -> HoverProbe {
        HoverProbe {
            logical_x: 0.0,
            logical_y: 0.0,
            scale: 2.0,
            pick_dimensions: Some((10, 10)),
            facet_id,
            label_count,
            resolved_label: Some(String::new()),
        }
    }

    fn full_probe() -> HoverProbe {
        HoverProbe {
            logical_x: 12.0,
            logical_y: 34.0,
            scale: 2.0,
            pick_dimensions: Some((10, 10)),
            facet_id: Some(5),
            label_count: Some(33),
            resolved_label: Some("C1".to_owned()),
        }
    }

    /// A snapshot in which each callback ran `invocations` times and last saw `probe`.
    fn seen_both(invocations: u64, probe: &HoverProbe) -> HoverDiagnosticSnapshot {
        let observation = HoverObservation {
            sequence: invocations,
            probe: probe.clone(),
        };
        HoverDiagnosticSnapshot {
            solid_invocations: invocations,
            diagram_invocations: invocations,
            solid: Some(observation.clone()),
            diagram: Some(observation),
            ..Default::default()
        }
    }

    #[test]
    fn both_views_word_a_probe_alike() {
        let snapshot = seen_both(3, &full_probe());
        assert_eq!(
            snapshot.describe_diagram(),
            "; Diagram hover callback ran 3 times; last at (12, 34) scale 2: pick buffer 10x10, labels 33, facet 5, label Some(\"C1\")"
        );
        let solid = "Solid hover callback ran 3 times; last at (12, 34) scale 2: pick buffer 10x10, labels 33, facet 5, label Some(\"C1\")";
        assert_eq!(
            snapshot.describe_solid(),
            format!("{solid}{}", FrameDiagnostics::default().describe())
        );
    }

    #[test]
    fn a_probe_without_a_picture_says_none() {
        let bare = HoverProbe {
            pick_dimensions: None,
            facet_id: None,
            label_count: None,
            resolved_label: None,
            ..full_probe()
        };
        assert_eq!(
            seen_both(1, &bare).describe_diagram(),
            "; Diagram hover callback ran 1 times; last at (12, 34) scale 2: pick buffer none, labels none, facet none, label None"
        );

        let past_the_table = HoverProbe {
            facet_id: Some(40),
            ..full_probe()
        };
        let text = seen_both(1, &past_the_table).describe_diagram();
        assert!(
            text.ends_with(
                "; MISMATCH: pick id 40 is outside the 33-entry label table (pick buffer and labels describe different stones)"
            ),
            "{text}"
        );

        let never = HoverDiagnosticSnapshot::default();
        assert_eq!(
            never.describe_solid(),
            "the Solid hover callback never ran (invocations=0, diagram=0): pointer moves did not reach the viewport"
        );
        assert_eq!(
            never.describe_diagram(),
            "; the Diagram hover callback never ran (invocations=0)"
        );
    }

    #[test]
    fn a_frame_at_the_window_is_counted_as_applied_or_superseded() {
        let mut frames = FrameDiagnostics::default();
        let before = frames.clone();
        let facts = FrameFacts {
            generation: 777_001,
            planned: true,
            has_masts: true,
            hover_len: 12,
            plane_count: 12,
            has_diagram: false,
        };
        frames.record(FrameEvent::of_frame(facts, true));
        let superseded = frames.clone();
        assert_eq!(superseded.planned_superseded, before.planned_superseded + 1);
        assert_eq!(superseded.planned_applied, before.planned_applied);

        frames.record(FrameEvent::of_frame(facts, false));
        let applied = frames.clone();
        assert_eq!(applied.planned_applied, superseded.planned_applied + 1);
        assert_eq!(applied.planned_superseded, superseded.planned_superseded);
        assert_eq!(applied.last_planned.map(|frame| frame.generation), Some(777_001));

        frames.clear_last_planned();
        assert!(frames.last_planned.is_none());
        assert_eq!(frames.planned_applied, applied.planned_applied);
        assert_eq!(frames.planned_superseded, applied.planned_superseded);
    }

    #[test]
    fn an_empty_table_next_to_a_pick_id_is_named() {
        let text = table_mismatch(&probe(Some(130), Some(0)));
        assert!(
            text.contains("MISMATCH") && text.contains("empty"),
            "{text}"
        );
    }

    #[test]
    fn an_id_past_the_table_is_named() {
        let text = table_mismatch(&probe(Some(40), Some(33)));
        assert!(text.contains("33-entry"), "{text}");
    }

    #[test]
    fn agreeing_tables_and_missing_sides_say_nothing() {
        assert_eq!(table_mismatch(&probe(Some(5), Some(33))).len(), 0);
        assert_eq!(table_mismatch(&probe(None, Some(0))).len(), 0);
        assert_eq!(table_mismatch(&probe(Some(5), None)).len(), 0);
    }
}
