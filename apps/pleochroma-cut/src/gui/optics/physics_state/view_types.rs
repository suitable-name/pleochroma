use super::{GlowSwatch, GrowthView, ModeSwatches};

/// One recipe row.
#[derive(Debug, Clone, PartialEq)]
pub struct RowView {
    /// Selectable id.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Amount with unit.
    pub amount_text: String,
    /// Unit label.
    pub unit: String,
    /// Log slider position.
    pub slider: f64,
    /// Share in the fractions view.
    pub fraction: f64,
    /// Share text.
    pub fraction_text: String,
    /// Locked for the solver.
    pub locked: bool,
    /// The data are an estimate or unknown.
    pub estimated: bool,
    /// Worst confidence behind the item.
    pub confidence: String,
    /// The tier word ("Measured", "Estimated", "From a grower's description"); empty for the
    /// older confidence values.
    pub tier: String,
    /// Sources popover text.
    pub sources: String,
}

/// One recipe of the last solve, in the list to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundView {
    /// What it holds ("Cr (Chromium) + Fe (Iron)").
    pub label: String,
    /// Its distance from the picked color ("dE 12.4", with the Greek delta).
    pub delta_text: String,
    /// It is the recipe in use.
    pub current: bool,
}

/// One "+ Add" entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddOptionView {
    /// Selectable id.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Whether it can be added now.
    pub enabled: bool,
    /// Why not.
    pub reason: String,
}

/// One treatment checkbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreatmentView {
    /// Treatment id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Conditions text.
    pub conditions: String,
    /// Whether it is on.
    pub active: bool,
}

/// The editing state of the dialog: the state differs from what the dialog opened with, and
/// undo and redo are available.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditFlags {
    /// The state differs from what the dialog opened with.
    pub dirty: bool,
    /// Undo available.
    pub can_undo: bool,
    /// Redo available.
    pub can_redo: bool,
}

/// Facts about the host and its catalogue data: the recipe predates the catalogue's data
/// version, the host is biaxial, and the host fixes crystal system and optical character.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostFlags {
    /// The recipe predates the catalogue's data version.
    pub data_updated: bool,
    /// A biaxial host (beta swatches shown).
    pub has_beta: bool,
    /// The host fixes crystal system and optical character.
    pub optics_locked: bool,
}

/// What the dialog's view shows besides the recipe: the strength + fractions view, and a
/// Delta-E readout above its warning threshold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DisplayFlags {
    /// Strength + fractions view.
    pub view_fractions: bool,
    /// dE above the warning threshold.
    pub match_warn: bool,
}

/// Everything the physics section shows, as plain data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhysicsView {
    /// Physics is the active mode.
    pub active: bool,
    /// The dialog's editing state: dirty, undo and redo.
    pub edit: EditFlags,
    /// Why the color cannot be saved (names the field); `None` when it can.
    pub mode_error: Option<String>,
    /// Selected host.
    pub host_index: usize,
    /// The data-confidence banner, if the host has non-verified coefficients.
    pub banner: Option<String>,
    /// Recipe rows.
    pub rows: Vec<RowView>,
    /// Addable items.
    pub add_options: Vec<AddOptionView>,
    /// Valid treatments.
    pub treatments: Vec<TreatmentView>,
    /// The Growth Chemistry section; `None` for a host without a Fermi model.
    pub growth: Option<GrowthView>,
    /// What the dialog's view shows: the strength + fractions view and the match warning.
    pub display: DisplayFlags,
    /// Recipe strength.
    pub strength: f64,
    /// Reference path.
    pub reference_path_mm: f32,
    /// Path label/hint.
    pub path_hint: String,
    /// D65 swatches.
    pub d65: Option<ModeSwatches>,
    /// 3200 K swatches.
    pub a: Option<ModeSwatches>,
    /// Facts about the host and its catalogue data: version, biaxial beta ray, optics lock.
    pub host: HostFlags,
    /// "Along this stone's path" D65 and 3200 K colors.
    pub stone: Option<([u8; 3], [u8; 3])>,
    /// Label of the row of the stone's own path.
    pub stone_text: String,
    /// color-change readout.
    pub color_change_text: String,
    /// The UV 365 nm and UV 395 nm glow swatches; `None` for a recipe without emitters.
    pub glow: Option<[GlowSwatch; 2]>,
    /// The readout of the material's own light: its strength and color.
    // Reads "Fluorescence: none / weak / strong <color>".
    pub fluorescence_text: String,
    /// "quenched by Fe" when a quencher took more than half of the yield, else empty.
    pub quench_text: String,
    /// The picked color.
    pub target: Option<[u8; 3]>,
    /// Delta-E readout against the picked color.
    pub match_text: String,
    /// A solve is running.
    pub solving: bool,
    /// Where the running solve is ("Solving... round 2 ..."); empty when none runs.
    pub progress_text: String,
    /// The running solve can be stopped with the closest recipe so far.
    pub can_stop: bool,
    /// Short note.
    pub note_text: String,
    /// The recipes of the last solve, its answer first; empty unless it found more than one.
    pub found: Vec<FoundView>,
}
