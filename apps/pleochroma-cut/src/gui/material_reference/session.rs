//! What the Material Reference window shows, as plain data: the rows, the view
//! ([`ViewPrefs`]), the selected material and the page. Nothing here touches Slint, so every
//! rule of the window (a header click reverses a sort, opening a hidden material clears the
//! filter, Copy Table copies what is visible) is a unit test.

use super::prefs::ViewPrefs;
use pleochroma_editor::material_reference::{
    Column, DispersionScale, Filter, Origin, ReferenceRow, filter_counts, filter_rows, sort_rows,
    table_text, text,
};

/// What the table shows, from one pass over the rows.
#[derive(Debug)]
pub(super) struct TableView<'a> {
    /// The rows the filter chip and the search text let through, in sort order.
    pub(super) rows: Vec<&'a ReferenceRow>,
    /// How many rows each filter chip would show for the search text.
    pub(super) counts: [usize; 5],
    /// The place of the selected material among `rows`.
    pub(super) selected: Option<usize>,
}

/// Which page of the window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    /// The table of every material.
    Table,
    /// The details of the selected material.
    Details,
}

impl Page {
    /// The value of `MaterialReferenceModel.page`.
    #[must_use]
    pub(super) const fn index(self) -> i32 {
        match self {
            Self::Table => 0,
            Self::Details => 1,
        }
    }
}

/// The window's state between two pushes to Slint.
#[derive(Debug, Clone)]
pub(super) struct Session {
    /// Every material, sorted by the view's column.
    rows: Vec<ReferenceRow>,
    /// The sort, filter, search and dispersion scale.
    prefs: ViewPrefs,
    /// The selected material's name, as the catalogue spells it.
    selected: Option<String>,
    /// The page on screen.
    page: Page,
    /// The key of the color variant shown on the details page; empty is the Material Default.
    variant_key: String,
    /// Whether the spectrum chart shows transmission instead of absorption.
    transmission: bool,
}

impl Session {
    /// A session over `rows` (in any order) with the saved `prefs`, on the table page.
    #[must_use]
    pub(super) fn new(rows: Vec<ReferenceRow>, prefs: ViewPrefs) -> Self {
        let mut session = Self {
            rows,
            prefs,
            selected: None,
            page: Page::Table,
            variant_key: String::new(),
            transmission: false,
        };
        session.resort();
        session
    }

    /// Re-sorts every row by the view's column, direction and dispersion scale.
    fn resort(&mut self) {
        sort_rows(
            &mut self.rows,
            self.prefs.column,
            self.prefs.descending,
            self.prefs.scale,
        );
    }

    /// Replaces the rows (the custom materials changed) and keeps the view and the selection.
    pub(super) fn set_rows(&mut self, rows: Vec<ReferenceRow>) {
        self.rows = rows;
        self.resort();
        let gone = self
            .selected
            .as_deref()
            .is_some_and(|name| self.find(name).is_none());
        if gone {
            self.selected = None;
            self.page = Page::Table;
        }
    }

    /// The view as it stands.
    #[must_use]
    pub(super) const fn prefs(&self) -> &ViewPrefs {
        &self.prefs
    }

    /// The page on screen.
    #[must_use]
    pub(super) const fn page(&self) -> Page {
        self.page
    }

    /// Shows the table page (the "All Materials" button).
    pub(super) const fn back(&mut self) {
        self.page = Page::Table;
    }

    /// The selected material's name.
    #[must_use]
    pub(super) fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The selected material's index: `n_D` of the base curve.
    #[must_use]
    pub(super) fn selected_ri(&self) -> Option<f64> {
        self.find(self.selected.as_deref()?)?.sort.ri
    }

    /// The key of the variant shown on the details page.
    #[must_use]
    pub(super) fn variant_key(&self) -> &str {
        &self.variant_key
    }

    /// Shows the color variant with `key` (empty: the Material Default).
    pub(super) fn set_variant_key(&mut self, key: &str) {
        key.clone_into(&mut self.variant_key);
    }

    /// Whether the spectrum chart shows transmission.
    #[must_use]
    pub(super) const fn transmission(&self) -> bool {
        self.transmission
    }

    /// Switches the spectrum chart between absorption (`false`) and transmission (`true`).
    pub(super) const fn set_transmission(&mut self, transmission: bool) {
        self.transmission = transmission;
    }

    /// The row called `name` (case-insensitive).
    fn find(&self, name: &str) -> Option<&ReferenceRow> {
        self.rows
            .iter()
            .find(|row| row.name.eq_ignore_ascii_case(name))
    }

    /// The rows the filter chip and the search text let through, in sort order.
    #[must_use]
    pub(super) fn visible(&self) -> Vec<&ReferenceRow> {
        filter_rows(&self.rows, self.prefs.filter, &self.prefs.query)
    }

    /// The visible rows, the chip counts and the selected place, searched once.
    #[must_use]
    pub(super) fn view(&self) -> TableView<'_> {
        let matching = filter_rows(&self.rows, Filter::All, &self.prefs.query);
        let counts = filter_counts(matching.iter().copied());
        let rows: Vec<&ReferenceRow> = matching
            .into_iter()
            .filter(|row| self.prefs.filter.admits(row.origin))
            .collect();
        let selected = self.selected.as_deref().and_then(|name| {
            rows.iter()
                .position(|row| row.name.eq_ignore_ascii_case(name))
        });
        TableView {
            rows,
            counts,
            selected,
        }
    }

    /// The position of the selected material among the visible rows.
    #[must_use]
    pub(super) fn selected_index(&self) -> Option<usize> {
        let name = self.selected.as_deref()?;
        self.visible()
            .iter()
            .position(|row| row.name.eq_ignore_ascii_case(name))
    }

    /// A header click: sorts by `column` ascending, or reverses the sort when the table is
    /// already sorted by it.
    pub(super) fn click_sort(&mut self, column: Column) {
        if self.prefs.column == column {
            self.prefs.descending = !self.prefs.descending;
        } else {
            self.prefs.column = column;
            self.prefs.descending = false;
        }
        self.resort();
    }

    /// Chooses the filter chip.
    pub(super) const fn set_filter(&mut self, filter: Filter) {
        self.prefs.filter = filter;
    }

    /// Sets the search text.
    pub(super) fn set_query(&mut self, query: &str) {
        query.clone_into(&mut self.prefs.query);
    }

    /// Chooses the dispersion convention.
    pub(super) fn set_scale(&mut self, scale: DispersionScale) {
        self.prefs.scale = scale;
        self.resort();
    }

    /// Selects the material called `name`. A material the filter or the search hides is brought
    /// into view by clearing both. Returns whether the catalogue has such a material, and
    /// whether the view changed to show it.
    pub(super) fn select(&mut self, name: &str) -> Selection {
        let Some(canonical) = self.find(name).map(|row| row.name.clone()) else {
            return Selection::Unknown;
        };
        let changed_material = self
            .selected
            .as_deref()
            .is_none_or(|current| !current.eq_ignore_ascii_case(&canonical));
        if changed_material {
            self.variant_key.clear();
        }
        self.selected = Some(canonical);
        let hidden = self.selected_index().is_none();
        if hidden {
            self.prefs.filter = Filter::All;
            self.prefs.query.clear();
        }
        Selection::Selected {
            view_changed: hidden,
        }
    }

    /// The name of the visible row `index`, `None` for an index outside the table.
    pub(super) fn name_at(&self, index: usize) -> Option<String> {
        Some(self.visible().get(index)?.name.clone())
    }

    /// Selects the material of the visible row `index`. Returns false outside the table, and
    /// then nothing changes. A visible row never clears the filter or the search.
    pub(super) fn select_row(&mut self, index: usize) -> bool {
        let Some(name) = self.name_at(index) else {
            return false;
        };
        self.select(&name);
        true
    }

    /// Switches to the details page.
    pub(super) const fn show_details(&mut self) {
        self.page = Page::Details;
    }

    /// The tab-separated text of the visible rows with its header, and how many rows it holds.
    #[must_use]
    pub(super) fn copy_text(&self) -> (String, usize) {
        let visible = self.view().rows;
        (table_text(&visible, self.prefs.scale), visible.len())
    }

    /// The subtitle: how many materials the table lists.
    #[must_use]
    pub(super) fn subtitle(&self) -> String {
        let own = self
            .rows
            .iter()
            .filter(|row| row.origin == Origin::Custom)
            .count();
        text::subtitle(self.rows.len() - own, own)
    }

    /// The footer's status line for a table of `shown` rows.
    #[must_use]
    pub(super) fn footer(&self, shown: usize) -> String {
        text::footer_text(
            shown,
            self.prefs.column,
            self.prefs.descending,
        )
    }
}

/// What [`Session::select`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Selection {
    /// The catalogue has no material of that name.
    Unknown,
    /// The material is selected; `view_changed` when the filter and the search were cleared to
    /// show it.
    Selected {
        /// Whether the filter chip and the search text were reset.
        view_changed: bool,
    },
}
