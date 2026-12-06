//! Name-based lookup ([`GemMaterial::by_name`]) and the built-in convenience
//! accessors (`diamond`/`ruby`/`sapphire`/`emerald`, and `ametrine`).

use super::GemMaterial;

/// Second names of built-in materials, lower case, each with the entry it stands for.
const NAME_ALIASES: &[(&str, &str)] = &[
    ("sphene", "Titanite (Sphene)"),
    ("titanite", "Titanite (Sphene)"),
    // Nanosital is sold as "nano gems"; it is a Si-Al-Mg-Zn glass-ceramic, the only one built in.
    ("nano gem", "Nanosital"),
    ("glass-ceramic", "Nanosital"),
    ("glass ceramic", "Nanosital"),
];

/// Whether `hay` contains `pat`, comparing ASCII letters in any case (every built-in name is
/// ASCII, which a test pins), without allocating.
fn contains_ignore_ascii_case(hay: &str, pat: &str) -> bool {
    pat.is_empty()
        || hay
            .as_bytes()
            .windows(pat.len())
            .any(|w| w.eq_ignore_ascii_case(pat.as_bytes()))
}

impl GemMaterial {
    /// Looks a material up by name, tolerating extra surrounding words in the query
    /// (e.g. a diagram title like "Fine Blue Sapphire").
    ///
    /// Unlike `render_setup::resolve_material`, which matches exact (ASCII case-insensitive)
    /// names only, this also accepts surrounding words and aliases.
    ///
    /// An exact match always wins outright. The substring fallback then prefers the
    /// LONGEST matching material name: "Zircon" is a substring of "Cubic Zirconia" and
    /// is listed earlier, so a naive first-match search silently returned Zircon —
    /// a completely different stone (`n_d` 1.92 vs 2.15) — for `by_name("Cubic Zirconia")`.
    #[must_use]
    pub fn by_name(name: &str) -> Option<Self> {
        let all = Self::built_in();
        if let Some(m) = all.iter().find(|m| m.name.eq_ignore_ascii_case(name)) {
            return Some(m.clone());
        }
        let needle = name.to_lowercase();
        let found = all
            .iter()
            .filter(|m| contains_ignore_ascii_case(name, &m.name))
            .max_by_key(|m| m.name.len())
            .cloned();
        // A material known under a second name finds its entry by either name alone ("Sphene
        // Oval" is Titanite (Sphene)), when no full material name matched.
        found.or_else(|| {
            NAME_ALIASES
                .iter()
                .find(|(alias, _)| needle.contains(alias))
                .and_then(|(_, material)| all.iter().find(|m| m.name == *material).cloned())
        })
    }

    /// The built-in material a second name stands for, matched as a whole name in any letter
    /// case: `"Sphene"` and `"titanite"` are `"Titanite (Sphene)"`, `"Nano Gem"` and
    /// `"glass-ceramic"` are `"Nanosital"`. `None` for any other name.
    #[must_use]
    pub fn alias_target(name: &str) -> Option<&'static str> {
        let lower = name.trim().to_lowercase();
        NAME_ALIASES
            .iter()
            .find(|(alias, _)| *alias == lower)
            .map(|(_, material)| *material)
    }

    /// Convenience accessor for the built-in Diamond material.
    ///
    /// # Panics
    ///
    /// Panics if `"Diamond"` is ever removed from the built-in list returned by
    /// [`all_materials`](Self::all_materials) -- this is an internal consistency
    /// invariant of this module (every name used by a convenience accessor below must
    /// have a matching entry there), not something a caller can trigger.
    #[must_use]
    pub fn diamond() -> Self {
        Self::by_name("Diamond").expect("\"Diamond\" must be present in all_materials()")
    }

    /// Convenience accessor for the built-in Ruby material.
    ///
    /// # Panics
    ///
    /// Panics if `"Ruby"` is ever removed from the built-in list returned by
    /// [`all_materials`](Self::all_materials) -- see [`diamond`](Self::diamond) for why.
    #[must_use]
    pub fn ruby() -> Self {
        Self::by_name("Ruby").expect("\"Ruby\" must be present in all_materials()")
    }

    /// Convenience accessor for the built-in Sapphire material.
    ///
    /// # Panics
    ///
    /// Panics if `"Sapphire"` is ever removed from the built-in list returned by
    /// [`all_materials`](Self::all_materials) -- see [`diamond`](Self::diamond) for why.
    #[must_use]
    pub fn sapphire() -> Self {
        Self::by_name("Sapphire").expect("\"Sapphire\" must be present in all_materials()")
    }

    /// Convenience accessor for the built-in Emerald material.
    ///
    /// # Panics
    ///
    /// Panics if `"Emerald"` is ever removed from the built-in list returned by
    /// [`all_materials`](Self::all_materials) -- see [`diamond`](Self::diamond) for why.
    #[must_use]
    pub fn emerald() -> Self {
        Self::by_name("Emerald").expect("\"Emerald\" must be present in all_materials()")
    }

    /// Convenience accessor for the built-in Ametrine material (bicolour quartz with colour
    /// zones).
    ///
    /// # Panics
    ///
    /// Panics if `"Ametrine"` is ever removed from the built-in list returned by
    /// [`all_materials`](Self::all_materials) -- see [`diamond`](Self::diamond) for why.
    #[must_use]
    pub fn ametrine() -> Self {
        Self::by_name("Ametrine").expect("\"Ametrine\" must be present in all_materials()")
    }
}
