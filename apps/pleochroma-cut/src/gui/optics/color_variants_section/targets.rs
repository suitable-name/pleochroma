//! Revision-bound targets for the material editor's delayed color variant actions.

use std::collections::HashMap;

use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_vault::model::zoning::MaterialColorVariantRow;

use super::super::color_variant_store::decode_color_variant;
use crate::gui::editor::fresh_design_uuid;

/// The exact vault row the cutter saw, with an opaque token that survives an unchanged refresh.
#[derive(Clone)]
pub(super) struct Target {
    token: String,
    row: MaterialColorVariantRow,
}

impl Target {
    pub(super) fn token(&self) -> &str {
        &self.token
    }

    pub(super) fn label(&self) -> &str {
        &self.row.label
    }

    /// The stored row the cutter saw.
    pub(super) const fn row(&self) -> &MaterialColorVariantRow {
        &self.row
    }
}

/// The editable row identities that belong to one window and its current material and vault.
#[derive(Default)]
pub(super) struct Targets {
    by_key: HashMap<String, Target>,
}

impl Targets {
    pub(super) fn clear(&mut self) {
        self.by_key.clear();
    }

    pub(super) fn get(&self, key: &str) -> Option<&Target> {
        self.by_key.get(key)
    }

    pub(super) fn resolve(&self, key: &str, token: &str) -> Option<&Target> {
        self.get(key).filter(|target| target.token() == token)
    }

    /// Replace the targets with the visible saved rows. A moved row keeps its token only when
    /// its entire stored revision is unchanged. An edited, removed or unreadable row loses it.
    /// Returns the variants and how many rows could not be decoded.
    pub(super) fn refresh(
        &mut self,
        rows: Vec<MaterialColorVariantRow>,
    ) -> (Vec<ColorVariant>, usize) {
        let mut previous = std::mem::take(&mut self.by_key);
        let mut variants = Vec::with_capacity(rows.len());
        let mut undecoded = 0;
        for row in rows {
            match decode_color_variant(&row) {
                Ok(variant) => {
                    let key = row.key.clone();
                    let target = previous
                        .remove(&key)
                        .filter(|target| target.row == row)
                        .unwrap_or_else(|| Target {
                            token: fresh_design_uuid(),
                            row,
                        });
                    self.by_key.insert(key, target);
                    variants.push(variant);
                }
                Err(error) => {
                    tracing::warn!("Color variant '{}' is not listed: {error:#}", row.key);
                    undecoded += 1;
                }
            }
        }
        (variants, undecoded)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::super::color_variant_store::COLOR_VARIANT_FORMAT_VERSION, *};

    fn row(key: &str, label: &str) -> MaterialColorVariantRow {
        MaterialColorVariantRow {
            key: key.to_owned(),
            material_name: "Sapphire".to_owned(),
            label: label.to_owned(),
            version: COLOR_VARIANT_FORMAT_VERSION,
            variant_json: concat!(
                r#"{"unit":"per_mm","reference_path_mm":7.0,"#,
                r#""absorption":{"o_ray":[],"e_ray":[],"pleochroic":false}}"#,
            )
            .to_owned(),
            created_utc: "same time".to_owned(),
            updated_utc: "same time".to_owned(),
        }
    }

    #[test]
    fn only_unchanged_revisions_rebind_in_the_same_window() {
        let b = row("user.b", "B");
        let c = row("user.c", "C");
        let mut first = Targets::default();
        let mut second = Targets::default();
        first.refresh(vec![b.clone(), c.clone()]);
        second.refresh(vec![b.clone(), c.clone()]);
        let token = first.get(&c.key).unwrap().token().to_owned();
        assert!(second.resolve(&c.key, &token).is_none());
        assert!(first.resolve(&b.key, &token).is_none());

        first.refresh(vec![row("user.copy", "A Copy"), b.clone(), c.clone()]);
        assert!(first.resolve(&c.key, &token).is_some());
        let mut changed = c.clone();
        changed.variant_json = changed.variant_json.replace("7.0", "8.0");
        first.refresh(vec![b, changed]);
        assert!(first.resolve(&c.key, &token).is_none());
        assert!(first.get(&c.key).is_some());

        let token = first.get(&c.key).unwrap().token().to_owned();
        first.clear();
        first.refresh(vec![c.clone()]);
        assert!(first.resolve(&c.key, &token).is_none());
        let token = first.get(&c.key).unwrap().token().to_owned();
        first.refresh(Vec::new());
        assert!(first.resolve(&c.key, &token).is_none());
    }
}
