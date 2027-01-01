/// What an edit does with one stored field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FieldEdit<T> {
    /// The field stays as it is.
    #[default]
    Keep,
    /// The field is emptied.
    Clear,
    /// The field takes this value.
    Set(T),
}

/// An edit of single metadata fields of one design. What it does not name stays as it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MetadataPatch {
    /// The new title of the entry; a blank one is refused.
    pub title: Option<String>,
    /// The free-text designer line.
    pub designer_info: FieldEdit<String>,
    /// The shape name.
    pub shape: FieldEdit<String>,
    /// The facet count text, such as `"57+8"`.
    pub facets_count: FieldEdit<String>,
    /// The refractive index.
    pub refractive_index: FieldEdit<f64>,
    /// The number of teeth of the index gear.
    pub index_gear: FieldEdit<i64>,
    /// The rotational symmetry order.
    pub symmetry_order: FieldEdit<i64>,
    /// Whether the design has mirror symmetry.
    pub mirror_symmetry: FieldEdit<bool>,
    /// The length to width ratio.
    pub lw_ratio: FieldEdit<f64>,
    /// The height to width ratio.
    pub hw_ratio: FieldEdit<f64>,
    /// The culet to width ratio.
    pub cw_ratio: FieldEdit<f64>,
    /// The pavilion to width ratio.
    pub pw_ratio: FieldEdit<f64>,
    /// The volume figure.
    pub volume: FieldEdit<f64>,
}
