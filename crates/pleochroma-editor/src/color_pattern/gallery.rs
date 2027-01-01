//! The "Start From..." gallery's tile lists: which tiles the three sections show, in which
//! order and under which title, and the pattern picking each would make.
//!
//! A front end draws each tile's thumbnail and maps the tiles onto its own row type.

use super::{
    edit,
    presets::{PresetState, gallery_presets, gallery_templates, typical_section},
};
use pleochroma::optics::materials::variants::{ColorVariant, TensorRank};
use pleochroma_cut_core::material::pattern::{ColorPattern, OwnColor, typical_patterns};

/// What the gallery is listed for.
#[derive(Debug, Clone, Copy)]
pub struct GallerySource<'a> {
    /// The pattern being edited.
    pub current: &'a ColorPattern,
    /// The stone's material name.
    pub material_name: &'a str,
    /// The stone width the pattern resolves at, millimeters.
    pub stone_width_mm: f64,
    /// The highest color rank a zone may have on the stone.
    pub rank: TensorRank,
    /// The stone's own color per direction.
    pub own: &'a OwnColor,
    /// The color variants of the stone's material.
    pub variants: &'a [ColorVariant],
    /// The saved presets, by name.
    pub saved_presets: &'a [(String, ColorPattern)],
    /// The stored presets this build cannot read, by name.
    pub unreadable_presets: &'a [(String, PresetState)],
}

/// One tile of a section.
#[derive(Debug, Clone, PartialEq)]
pub struct GalleryTile {
    /// Tells tiles apart, for a thumbnail cache.
    pub id: String,
    /// The label under the tile.
    pub label: String,
    /// The pattern picking the tile makes.
    pub pattern: ColorPattern,
    /// A preset's stored name: what a delete addresses. Empty for the other sections.
    pub key: String,
    /// A stored preset this build cannot read: no thumbnail, and its tile explains instead.
    pub unreadable: bool,
    /// It ships with the program: it can be picked, not deleted.
    pub built_in: bool,
}

/// The three sections of the gallery.
#[derive(Debug, Clone, PartialEq)]
pub struct Gallery {
    /// The title of the typical section; empty when the species has none.
    pub typical_section: String,
    /// The species' typical patterns.
    pub typical: Vec<GalleryTile>,
    /// The templates.
    pub templates: Vec<GalleryTile>,
    /// My Presets: the readable presets, then the unreadable ones.
    pub presets: Vec<GalleryTile>,
}

/// A tile that can be picked and has no stored name.
const fn tile(id: String, label: String, pattern: ColorPattern) -> GalleryTile {
    GalleryTile {
        id,
        label,
        pattern,
        key: String::new(),
        unreadable: false,
        built_in: false,
    }
}

/// The gallery for `source`.
#[must_use]
pub fn gallery(source: &GallerySource<'_>) -> Gallery {
    let &GallerySource {
        current,
        material_name,
        stone_width_mm,
        rank,
        own,
        variants,
        saved_presets,
        unreadable_presets,
    } = source;
    let typical = typical_patterns(material_name)
        .iter()
        .enumerate()
        .map(|(at, entry)| {
            tile(
                format!("typical:{at}:{}", entry.label),
                entry.label.to_owned(),
                edit::with_typical(current, entry, own, variants, stone_width_mm),
            )
        })
        .collect();
    let templates = gallery_templates(material_name)
        .into_iter()
        .map(|id| {
            tile(
                format!("template:{}", id.label()),
                id.label().to_owned(),
                edit::with_template(current, id, stone_width_mm, rank),
            )
        })
        .collect();
    let mut presets: Vec<GalleryTile> = gallery_presets(saved_presets)
        .into_iter()
        .map(|preset| GalleryTile {
            key: preset.name.clone(),
            built_in: preset.built_in,
            ..tile(
                format!("preset:{}", preset.name),
                preset.name,
                edit::with_preset(current, &preset.pattern, stone_width_mm),
            )
        })
        .collect();
    // The presets this build cannot read come last, so the cutter can reach and delete them.
    presets.extend(unreadable_presets.iter().map(|(name, _)| GalleryTile {
        key: name.clone(),
        unreadable: true,
        ..tile(
            format!("unreadable:{name}"),
            format!("{name} (unreadable)"),
            current.clone(),
        )
    }));
    Gallery {
        typical_section: typical_section(material_name),
        typical,
        templates,
        presets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    fn labels(tiles: &[GalleryTile]) -> Vec<&str> {
        tiles.iter().map(|tile| tile.label.as_str()).collect()
    }

    /// The one tile list both front ends show. Fails when a section's order, a label,
    /// the title, a delete key or the unreadable mark changes.
    #[test]
    fn a_tourmaline_lists_all_four_kinds_in_order() {
        let current = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
        let own = OwnColor::single([40.0, 45.0, 265.0]);
        let saved = [(
            "Mine".to_owned(),
            template(TemplateId::Banded, PatternAxis::TABLE_NORMAL),
        )];
        let unreadable = [("Broken".to_owned(), PresetState::Damaged)];
        let listed = gallery(&GallerySource {
            current: &current,
            material_name: "Tourmaline",
            stone_width_mm: 7.0,
            rank: TensorRank::Uniaxial,
            own: &own,
            variants: &[],
            saved_presets: &saved,
            unreadable_presets: &unreadable,
        });
        assert_eq!(listed.typical_section, "Typical for Tourmaline");
        assert_eq!(
            labels(&listed.typical),
            ["Watermelon", "Reverse Watermelon", "Bicolor", "Tricolor"]
        );
        assert_eq!(
            labels(&listed.templates),
            ["Uniform", "Banded", "Core and Rim", "Split", "Sectors"]
        );
        assert_eq!(
            labels(&listed.presets),
            ["Ametrine", "Mine", "Broken (unreadable)"]
        );
        assert_eq!(listed.typical[0].id, "typical:0:Watermelon");
        assert_eq!(listed.templates[1].id, "template:Banded");
        let keys: Vec<&str> = listed.presets.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(keys, ["Ametrine", "Mine", "Broken"]);
        let marked: Vec<bool> = listed.presets.iter().map(|t| t.unreadable).collect();
        assert_eq!(marked, [false, false, true]);
        let built_in: Vec<bool> = listed.presets.iter().map(|t| t.built_in).collect();
        assert_eq!(built_in, [true, false, false]);
        assert!(listed.typical.iter().all(|t| !t.built_in));
        assert!(listed.templates.iter().all(|t| !t.built_in));
        assert_eq!(listed.presets[2].pattern, current);
        assert!(listed.templates.iter().all(|t| t.key.is_empty()));
    }
}
