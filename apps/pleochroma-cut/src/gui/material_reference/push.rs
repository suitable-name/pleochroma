//! Copies the window's plain data ([`Session`], [`MaterialDetail`]) into the properties of
//! `MaterialReferenceModel`. Every function here only sets properties; the decisions are made in
//! `session.rs` and in `pleochroma_editor::material_reference`.

use super::{
    actions::is_own_color,
    prefs::{FILTERS, column_index, filter_index},
    session::Session,
};
use crate::gui::model_sync::{push_rows, sync_rows};
use crate::{
    BandRow, ColorRow, CurveSeries, DataRow, MaterialReferenceModel, RefChip, RefGuide, RefHeader,
    RefHover, RefRow, RefTick, SpectrumRay, VariantRow,
};
use pleochroma_editor::material_reference::{
    DispersionScale, MaterialDetail, ReferenceRow,
    curves::{AxisTick, FraunhoferGuide},
    detail::{DetailRow, Swatch, WeightDetail},
    text::{
        DASH, DISPERSION_TOGGLE_TOOLTIP, SEARCH_MATCHES, SEARCH_PLACEHOLDER, filter_hint,
        filter_label,
    },
};
use slint::{Color, Model as _, ModelRc, SharedString, VecModel};
use std::fmt::Write as _;

/// A slint color from an sRGB triple.
const fn color(rgb: [u8; 3]) -> Color {
    Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// A model of `items`.
fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// `text`, or a dash when it is empty or missing.
fn or_dash(text: Option<&str>) -> SharedString {
    text.filter(|value| !value.is_empty())
        .unwrap_or(DASH)
        .into()
}

/// The table row of `row` for the dispersion convention `scale`.
fn ref_row(row: &ReferenceRow, scale: DispersionScale) -> RefRow {
    let dispersion = match scale {
        DispersionScale::BG => &row.dispersion_bg_text,
        DispersionScale::FC => &row.dispersion_fc_text,
    };
    let hardness_hi = row.gem.hardness_range.map_or(-1.0, |(_, high)| high);
    let hardness = or_dash(row.gem.hardness.as_deref());
    let toughness = or_dash(row.gem.toughness.as_deref());
    let cleavage = or_dash(row.gem.cleavage.as_deref());
    let summary = format!(
        "{}, {}, {}, refractive index {}, birefringence {}, dispersion {}, specific gravity {}, \
         hardness {}, toughness {}, cleavage {}",
        row.name,
        row.crystal_system,
        row.optic_character,
        row.ri_text,
        row.birefringence_text,
        dispersion,
        row.sg_text,
        hardness,
        toughness,
        cleavage,
    );
    RefRow {
        name: row.name.as_str().into(),
        tag: row.origin.tag().into(),
        swatch: color(row.swatch),
        crystal_system: row.crystal_system.as_str().into(),
        optic_character: row.optic_character.as_str().into(),
        ri: row.ri_text.as_str().into(),
        birefringence: row.birefringence_text.as_str().into(),
        dispersion: dispersion.as_str().into(),
        sg: row.sg_text.as_str().into(),
        hardness,
        hardness_hi,
        toughness,
        cleavage,
        summary: summary.into(),
    }
}

pub(super) fn push_weight(
    model: &MaterialReferenceModel<'_>,
    weight: &WeightDetail,
    design_open: bool,
) {
    model.set_weight_line(weight.sg_text.as_str().into());
    model.set_weight_basis(weight.basis_note.as_deref().unwrap_or_default().into());
    let design = weight.design_line.as_deref().unwrap_or(if design_open {
        "Design weight unavailable"
    } else {
        ""
    });
    model.set_weight_design(design.into());
}

/// Sets the texts that never change: the chips' names and tooltips, the search field's texts
/// and the tooltip of the Dispersion switch.
pub(super) fn push_fixed_texts(model_global: &MaterialReferenceModel<'_>) {
    let labels: Vec<SharedString> = FILTERS
        .iter()
        .map(|&filter| filter_label(filter).into())
        .collect();
    let hints: Vec<SharedString> = FILTERS
        .iter()
        .map(|&filter| filter_hint(filter).into())
        .collect();
    model_global.set_filter_labels(model(labels));
    model_global.set_filter_hints(model(hints));
    model_global.set_search_placeholder(SEARCH_PLACEHOLDER.into());
    model_global.set_search_matches(SEARCH_MATCHES.into());
    model_global.set_dispersion_hint(DISPERSION_TOGGLE_TOOLTIP.into());
}

/// Pushes the place of the chosen material among the visible rows, -1 for none.
pub(super) fn push_selection(model_global: &MaterialReferenceModel<'_>, session: &Session) {
    model_global.set_selected(
        session
            .selected_index()
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1),
    );
}

/// Pushes the table: the visible rows, the counts on the chips, the view, the selection, the
/// subtitle, the footer and the page.
pub(super) fn push_table(model_global: &MaterialReferenceModel<'_>, session: &Session) {
    let prefs = session.prefs();
    let view = session.view();
    let rows: Vec<RefRow> = view
        .rows
        .iter()
        .map(|row| ref_row(row, prefs.scale))
        .collect();
    // The chips count what the search leaves, whatever filter is chosen.
    let counts: Vec<i32> = view
        .counts
        .iter()
        .map(|count| i32::try_from(*count).unwrap_or(i32::MAX))
        .collect();
    let shown = rows.len();
    sync_rows(
        &model_global.get_rows(),
        rows,
        |row| row.name.clone(),
        |new| model_global.set_rows(new),
    );
    push_rows(&model_global.get_filter_counts(), counts, |new| {
        model_global.set_filter_counts(new);
    });
    model_global.set_sort_column(column_index(prefs.column));
    model_global.set_sort_descending(prefs.descending);
    model_global.set_filter(filter_index(prefs.filter));
    model_global.set_query(prefs.query.as_str().into());
    model_global.set_dispersion_bg(prefs.scale == DispersionScale::BG);
    model_global.set_selected(
        view.selected
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1),
    );
    model_global.set_subtitle(session.subtitle().into());
    model_global.set_footer(session.footer(shown).into());
    model_global.set_page(session.page().index());
}

/// A data row of a card.
fn data_row(row: &DetailRow) -> DataRow {
    DataRow {
        label: row.label.as_str().into(),
        value: row.value.as_str().into(),
        note: row.note.as_str().into(),
        tooltip: row.tooltip.as_str().into(),
        missing: row.missing,
    }
}

/// A plain label and value row.
fn text_row(label: &str, value: &str) -> DataRow {
    DataRow {
        label: label.into(),
        value: value.into(),
        note: SharedString::default(),
        tooltip: SharedString::default(),
        missing: false,
    }
}

/// A chart tick.
fn tick(tick: &AxisTick) -> RefTick {
    RefTick {
        text: tick.text.as_str().into(),
        position: tick.position,
    }
}

/// A Fraunhofer guide line.
fn guide(guide: &FraunhoferGuide) -> RefGuide {
    RefGuide {
        label: guide.label.into(),
        x: guide.x,
    }
}

/// One color of the Colors card with its out-of-gamut flag.
const fn swatch_color(swatch: Swatch) -> Color {
    color(swatch.srgb)
}

/// The hover cards of the index chart: one per sampled wavelength.
fn hover_cards(detail: &MaterialDetail) -> Vec<RefHover> {
    detail
        .ri
        .samples
        .iter()
        .map(|sample| {
            let mut text = format!("\u{3bb} {:.0} nm", sample.wavelength_nm);
            for (series, index) in detail.ri.series.iter().zip(&sample.indices) {
                let _ = write!(text, " \u{b7} {} {index:.4}", series.label);
            }
            RefHover {
                x: sample.x,
                text: text.into(),
            }
        })
        .collect()
}

/// The refractive-index card.
fn push_index(model_global: &MaterialReferenceModel<'_>, detail: &MaterialDetail) {
    let ri = &detail.ri;
    let series: Vec<CurveSeries> = ri
        .series
        .iter()
        .map(|series| CurveSeries {
            label: series.label.as_str().into(),
            value: series.nd_text.as_str().into(),
            path: series.path.as_str().into(),
            ink: i32::try_from(series.ink).unwrap_or(0),
        })
        .collect();
    push_rows(&model_global.get_ri_series(), series, |new| {
        model_global.set_ri_series(new);
    });
    let y_ticks = ri.y_ticks.iter().map(tick).collect();
    push_rows(&model_global.get_ri_y_ticks(), y_ticks, |new| {
        model_global.set_ri_y_ticks(new);
    });
    let x_ticks = ri.x_ticks.iter().map(tick).collect();
    push_rows(&model_global.get_ri_x_ticks(), x_ticks, |new| {
        model_global.set_ri_x_ticks(new);
    });
    let guides = ri.guides.iter().map(guide).collect();
    push_rows(&model_global.get_ri_guides(), guides, |new| {
        model_global.set_ri_guides(new);
    });
    model_global.set_ri_readout(ri.readout.as_str().into());
    model_global.set_ri_model_line(ri.model_line.as_str().into());
    push_rows(&model_global.get_ri_hover(), hover_cards(detail), |new| {
        model_global.set_ri_hover(new);
    });
}

/// One ray of the spectrum card as plain values.
struct RayRow {
    label: String,
    path: String,
    ink: i32,
    swatch: Color,
    bands: Vec<BandRow>,
}

/// The rays of the spectrum card, each with the curve of the chosen mode and its own bands.
fn spectrum_rays(detail: &MaterialDetail, transmission: bool) -> Vec<RayRow> {
    detail
        .spectrum
        .series
        .iter()
        .map(|ray| RayRow {
            label: ray.label.clone(),
            path: if transmission {
                ray.transmission_path.clone()
            } else {
                ray.absorption_path.clone()
            },
            ink: i32::try_from(ray.ink).unwrap_or(0),
            swatch: color(ray.swatch),
            bands: ray
                .bands
                .iter()
                .map(|band| BandRow {
                    ray: band.ray.as_str().into(),
                    center: format!("{:.0} nm", band.center_nm).into(),
                    width: band.width_text.as_str().into(),
                    peak: band.peak_text.as_str().into(),
                    shape: band.shape.as_str().into(),
                })
                .collect(),
        })
        .collect()
}

/// Brings the rays of the spectrum card up to date. A ray keeps the band model of its
/// position, so a change of the mode writes the curve alone.
fn push_rays(model_global: &MaterialReferenceModel<'_>, rays: Vec<RayRow>) {
    let shown = model_global.get_spectrum_series();
    let rows: Vec<SpectrumRay> = rays
        .into_iter()
        .enumerate()
        .map(|(index, ray)| {
            let bands = match shown.row_data(index) {
                Some(old) => {
                    let mut kept = old.bands.clone();
                    push_rows(&old.bands, ray.bands, |new| kept = new);
                    kept
                }
                None => model(ray.bands),
            };
            SpectrumRay {
                label: ray.label.into(),
                path: ray.path.into(),
                ink: ray.ink,
                swatch: ray.swatch,
                bands,
            }
        })
        .collect();
    push_rows(&shown, rows, |new| {
        model_global.set_spectrum_series(new);
    });
}

/// The spectrum card: the chart of the chosen mode and the rays with their swatches and bands.
fn push_spectrum(
    model_global: &MaterialReferenceModel<'_>,
    detail: &MaterialDetail,
    transmission: bool,
) {
    let spectrum = &detail.spectrum;
    push_rays(model_global, spectrum_rays(detail, transmission));
    let x_ticks = spectrum.x_ticks.iter().map(tick).collect();
    push_rows(&model_global.get_spectrum_x_ticks(), x_ticks, |new| {
        model_global.set_spectrum_x_ticks(new);
    });
    model_global.set_spectrum_summary(spectrum.summary.as_str().into());
    model_global.set_spectrum_provenance(spectrum.provenance.as_str().into());
    model_global.set_spectrum_variant(spectrum.variant_label.as_str().into());
    model_global.set_spectrum_estimated(spectrum.estimated);
    model_global.set_spectrum_tooltip(spectrum.transmission_tooltip.as_str().into());
    model_global.set_spectrum_transmission(transmission);
}

/// The colors card, the variant list and the effects line.
fn push_colors_and_variants(model_global: &MaterialReferenceModel<'_>, detail: &MaterialDetail) {
    let colors: Vec<ColorRow> = detail
        .colors
        .rows
        .iter()
        .map(|row| ColorRow {
            label: row.label.as_str().into(),
            daylight: swatch_color(row.daylight),
            incandescent: swatch_color(row.incandescent),
            daylight_clipped: row.daylight.out_of_gamut,
            incandescent_clipped: row.incandescent.out_of_gamut,
            face_up: row.face_up,
        })
        .collect();
    push_rows(&model_global.get_color_rows(), colors, |new| {
        model_global.set_color_rows(new);
    });
    model_global.set_color_note(detail.colors.note.as_str().into());
    let variants: Vec<VariantRow> = detail
        .variants
        .iter()
        .map(|variant| VariantRow {
            key: variant.key.as_str().into(),
            label: variant.label.as_str().into(),
            swatch: color(variant.swatch),
            source: variant.source_line.as_str().into(),
            estimated: variant.estimated,
        })
        .collect();
    let selected = detail
        .variants
        .iter()
        .find(|variant| variant.selected)
        .map_or("", |variant| variant.key.as_str());
    sync_rows(
        &model_global.get_variant_rows(),
        variants,
        |row| row.key.clone(),
        |new| model_global.set_variant_rows(new),
    );
    model_global.set_selected_variant(selected.into());
    model_global.set_variant_is_own_color(is_own_color(detail, selected));
    model_global.set_effects_summary(detail.effects.summary.as_str().into());
}

/// The durability, weight and source cards.
fn push_facts(
    model_global: &MaterialReferenceModel<'_>,
    detail: &MaterialDetail,
    design_open: bool,
) {
    let durability = &detail.durability;
    let rows = durability.rows.iter().map(data_row).collect();
    push_rows(&model_global.get_durability_rows(), rows, |new| {
        model_global.set_durability_rows(new);
    });
    let mohs_hi = durability.mohs_range.map_or(-1.0, |(_, high)| high);
    model_global.set_mohs_hi(mohs_hi);
    model_global.set_durability_notes(durability.notes.join("\n").into());
    model_global.set_care(durability.care.as_str().into());
    model_global.set_sources(durability.sources.as_str().into());
    let weight = &detail.weight;
    push_weight(model_global, weight, design_open);
    let groups: Vec<DataRow> = detail
        .sources
        .iter()
        .map(|group| text_row(&group.title, &group.lines.join("\n")))
        .collect();
    push_rows(&model_global.get_source_groups(), groups, |new| {
        model_global.set_source_groups(new);
    });
}

/// The header: names, family line, the split swatch and the chips.
fn push_header(model_global: &MaterialReferenceModel<'_>, detail: &MaterialDetail) {
    let header = &detail.header;
    let chips: Vec<RefChip> = header
        .chips
        .iter()
        .map(|chip| RefChip {
            text: chip.text.as_str().into(),
            tooltip: chip.tooltip.as_str().into(),
            highlight: chip.highlight,
        })
        .collect();
    // The same model keeps an unchanged header an equal value.
    let shown = model_global.get_header().chips;
    let mut kept = shown.clone();
    push_rows(&shown, chips, |new| kept = new);
    model_global.set_header(RefHeader {
        name: header.name.as_str().into(),
        family: header.family_line.as_str().into(),
        swatch_day: color(header.swatch_daylight),
        swatch_night: color(header.swatch_incandescent),
        chips: kept,
        custom: detail.is_custom,
    });
}

/// Pushes every card of the details page. `design_open` shows the Use for Design button.
pub(super) fn push_detail(
    model_global: &MaterialReferenceModel<'_>,
    detail: &MaterialDetail,
    transmission: bool,
    design_open: bool,
) {
    push_header(model_global, detail);
    push_index(model_global, detail);
    let optics = detail.optics.rows.iter().map(data_row).collect();
    push_rows(&model_global.get_optics_rows(), optics, |new| {
        model_global.set_optics_rows(new);
    });
    push_spectrum(model_global, detail, transmission);
    push_colors_and_variants(model_global, detail);
    push_facts(model_global, detail, design_open);
    model_global.set_can_use_for_design(design_open);
}

#[cfg(test)]
mod tests {
    use super::{color, push_detail, push_fixed_texts, push_spectrum, spectrum_rays};
    use crate::{BandRow, MaterialReferenceModel, MaterialReferenceWindow};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{
        material_lookup::EditorMaterialLookup,
        material_reference::{
            DetailContext, MaterialDetail, material_detail, material_detail_for_variant,
            text::{DISPERSION_TOGGLE_TOOLTIP, SEARCH_MATCHES, SEARCH_PLACEHOLDER},
        },
    };
    use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString};

    fn strings(model: &ModelRc<SharedString>) -> Vec<String> {
        model.iter().map(String::from).collect()
    }

    fn page_of(name: &str) -> MaterialDetail {
        material_detail(
            name,
            &EditorMaterialLookup::new(&[]),
            &DetailContext::default(),
        )
        .expect("a built-in material has a page")
    }

    #[test]
    fn each_ray_brings_its_own_bands() {
        let detail = page_of("Alexandrite");
        let series = &detail.spectrum.series;
        assert_eq!(series.len(), 3);
        let absorption = spectrum_rays(&detail, false);
        let transmission = spectrum_rays(&detail, true);
        for (rays, through) in [(&absorption, false), (&transmission, true)] {
            assert_eq!(rays.len(), 3);
            for (ray, source) in rays.iter().zip(series) {
                assert_eq!(ray.label, source.label);
                assert_eq!(ray.swatch, color(source.swatch));
                assert_eq!(usize::try_from(ray.ink).ok(), Some(source.ink));
                assert_eq!(ray.bands.len(), source.bands.len());
                for (band, wanted) in ray.bands.iter().zip(&source.bands) {
                    assert_eq!(band.center, format!("{:.0} nm", wanted.center_nm).as_str());
                }
                let path = if through {
                    &source.transmission_path
                } else {
                    &source.absorption_path
                };
                assert_eq!(&ray.path, path);
            }
        }
        for (one, other) in absorption.iter().zip(&transmission) {
            assert_eq!(one.label, other.label);
            assert_eq!(one.ink, other.ink);
            assert_eq!(one.swatch, other.swatch);
            assert_eq!(one.bands, other.bands);
        }
        assert_eq!(spectrum_rays(&page_of("Diamond"), false).len(), 1);
    }

    #[test]
    fn switching_the_mode_keeps_the_band_models() {
        on_ui_thread(|| {
            let window = MaterialReferenceWindow::new().expect("the window is built");
            let model = window.global::<MaterialReferenceModel>();
            let alexandrite = page_of("Alexandrite");
            push_spectrum(&model, &alexandrite, false);
            let rays = model.get_spectrum_series();
            let shown: Vec<(ModelRc<BandRow>, SharedString)> = rays
                .iter()
                .map(|ray| (ray.bands, ray.path))
                .collect();
            assert_eq!(shown.len(), 3);

            push_spectrum(&model, &alexandrite, true);
            assert_eq!(model.get_spectrum_series(), rays);
            for (index, (bands, path)) in shown.iter().enumerate() {
                let ray = rays.row_data(index).expect("the ray");
                assert!(&ray.bands == bands, "{index}");
                assert_ne!(&ray.path, path, "{index}");
            }

            push_spectrum(&model, &page_of("Diamond"), false);
            assert_eq!(model.get_spectrum_series().row_count(), 1);
            push_spectrum(&model, &alexandrite, false);
            let again = model.get_spectrum_series();
            assert_eq!(again.row_count(), 3);
            for (ray, source) in again.iter().zip(&alexandrite.spectrum.series) {
                assert_eq!(ray.bands.row_count(), source.bands.len());
            }
        });
    }

    #[test]
    fn the_variant_rows_are_brought_up_to_date_by_key() {
        on_ui_thread(|| {
            let window = MaterialReferenceWindow::new().expect("the window is built");
            let model = window.global::<MaterialReferenceModel>();
            let lookup = EditorMaterialLookup::new(&[]);
            let detail = |key: &str| {
                material_detail_for_variant("Sapphire", &lookup, &DetailContext::default(), key)
                    .expect("Sapphire has a page")
            };
            let first = detail("");
            let second = first.variants[1].key.clone();

            push_detail(&model, &first, false, true);
            let rows = model.get_variant_rows();
            let chips = model.get_header().chips;
            assert!(model.get_variant_is_own_color());

            push_detail(&model, &detail(&second), false, true);
            assert_eq!(model.get_variant_rows(), rows);
            assert_eq!(model.get_header().chips, chips);
            let keys: Vec<String> = rows.iter().map(|row| row.key.into()).collect();
            let wanted: Vec<String> = detail(&second)
                .variants
                .iter()
                .map(|variant| variant.key.clone())
                .collect();
            assert_eq!(keys, wanted);
            assert_eq!(model.get_selected_variant(), second.as_str());
            assert!(!model.get_variant_is_own_color());
        });
    }

    #[test]
    fn the_window_gets_the_chip_texts_once() {
        on_ui_thread(|| {
            let window = MaterialReferenceWindow::new().expect("the window is built");
            let model = window.global::<MaterialReferenceModel>();
            push_fixed_texts(&model);
            assert_eq!(
                strings(&model.get_filter_labels()),
                ["All", "Natural", "Synthetic", "Glass", "My Materials"]
            );
            assert_eq!(
                strings(&model.get_filter_hints()),
                [
                    "Show every material.",
                    "Show only natural materials.",
                    "Show only synthetic materials.",
                    "Show only glasses.",
                    "Show only your own materials.",
                ]
            );
            assert_eq!(model.get_search_placeholder(), SEARCH_PLACEHOLDER);
            assert_eq!(model.get_search_matches(), SEARCH_MATCHES);
            assert_eq!(model.get_dispersion_hint(), DISPERSION_TOGGLE_TOOLTIP);
        });
    }
}
