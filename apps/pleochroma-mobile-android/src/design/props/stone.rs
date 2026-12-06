//! The Stone tab: its pages (settings, material picker, color picker, custom-material
//! form), the picks, the effect sliders and the custom-material form.

use std::cell::RefCell;

use pleochroma_cut_core::MaterialSelection;
use pleochroma_mobile_core::{
    app_state::AppState,
    design_props::{
        ColorRow, CustomMaterialInput, DetailColor, DetailCurve, DetailLine, DetailTick,
        MaterialRow, add_custom_material, apply_axis_preset, axis_preset_rows, body_color_names,
        body_color_swatch, color_rows, material_details, material_rows, select_material,
        set_color_entry, set_crystal_axis, set_edge_rounding, set_frosted_girdle,
        set_inclusion_haze, set_second_axis, stone_view, use_material_axis,
    },
};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use super::{Pushed, bind0, bind1, finish, string_model, with_pushed};
use crate::{
    AppWindow, ColorPairItem, CurveItem, LineItem, MaterialItem, PropsModel, Shell, TickItem,
    design::Shared, push::toast,
};

/// How far a slider must have moved from the design's value to count as a change. Anything
/// closer is the float round trip of an untouched control and must not write the design.
const SLIDER_EPSILON: f32 = 1e-6;

/// Connects the Stone tab's callbacks.
pub(super) fn wire(window: &AppWindow, state: &Shared) {
    let props = window.global::<PropsModel>();
    props.on_open_page(bind1(window, state, open_page));
    props.on_material_query_changed(bind1(window, state, material_query_changed));
    props.on_pick_material(bind1(window, state, pick_material));
    props.on_pick_color(bind1(window, state, pick_color));
    props.on_effects_released(bind0(window, state, effects_released));
    props.on_axis_preset_picked(bind1(window, state, axis_preset_picked));
    props.on_axis_as_material(bind0(window, state, axis_as_material));
    props.on_save_custom(bind0(window, state, save_custom));
}

/// The Slint row of a material.
fn material_item(row: &MaterialRow) -> MaterialItem {
    MaterialItem {
        name: row.name.as_str().into(),
        detail: row.detail_text().into(),
        custom: row.is_custom,
        selected: row.is_selected,
    }
}

/// The Slint row of a body color: its name, one line about it and whether it is the design's.
fn color_item(row: &ColorRow) -> MaterialItem {
    MaterialItem {
        name: row.label.as_str().into(),
        detail: row.detail.as_str().into(),
        custom: false,
        selected: row.is_selected,
    }
}

/// What the Material Details page was last built for: the design's material name, the number of
/// custom materials, the stone width (as bits, since the colors and the transmission depend on
/// it) and the design's generation with whether a solve matches it (the weight estimate of the
/// specific-gravity row needs the solved stone).
type DetailsKey = (Option<String>, usize, Option<u64>, u64, bool);

thread_local! {
    /// The key of the page last pushed. The page works out spectra and curves, so it is rebuilt
    /// only when the key moves or the page opens.
    static DETAILS_KEY: RefCell<Option<DetailsKey>> = const { RefCell::new(None) };
}

/// The Slint color of sRGB bytes.
const fn rgb(bytes: [u8; 3]) -> Color {
    Color::from_rgb_u8(bytes[0], bytes[1], bytes[2])
}

/// The Slint row of a curve of the details page.
fn curve_item(curve: &DetailCurve) -> CurveItem {
    CurveItem {
        label: curve.label.as_str().into(),
        ink: curve.ink,
        path: curve.path.as_str().into(),
        swatch: curve.swatch.map_or(Color::from_argb_u8(0, 0, 0, 0), rgb),
        has_swatch: curve.swatch.is_some(),
    }
}

/// The Slint row of a gridline of the details page.
fn tick_item(tick: &DetailTick) -> TickItem {
    TickItem {
        text: tick.text.as_str().into(),
        position: tick.position,
    }
}

/// The Slint row of a color pair of the details page.
fn color_pair_item(row: &DetailColor) -> ColorPairItem {
    ColorPairItem {
        label: row.label.as_str().into(),
        daylight: rgb(row.daylight),
        incandescent: rgb(row.incandescent),
        face_up: row.face_up,
    }
}

/// The Slint row of a gem-data line of the details page.
fn line_item(line: &DetailLine) -> LineItem {
    LineItem {
        label: line.label.as_str().into(),
        value: line.value.as_str().into(),
        note: line.note.as_str().into(),
    }
}

/// A Slint model of `items`.
fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// Pushes the Material Details page when the material, the custom materials or the stone width
/// differ from what was pushed last. A design with no known material gets an empty page.
fn push_details(props: &PropsModel, state: &AppState) {
    let design = &state.session.design;
    let generation = state.session.current_generation();
    let key: DetailsKey = (
        design.material.name.clone(),
        state.props.custom_materials.len(),
        design.girdle_diameter_mm.map(f64::to_bits),
        generation,
        state.solve.is_current(generation),
    );
    if DETAILS_KEY.with(|cell| cell.borrow().as_ref() == Some(&key)) {
        return;
    }
    let view = material_details(state);
    props.set_details_title(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.title.as_str().into()),
    );
    props.set_details_subtitle(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.subtitle.as_str().into()),
    );
    props.set_details_chips(string_model(
        view.as_ref()
            .map_or_else(Vec::new, |view| view.chips.clone()),
    ));
    props.set_details_rays(model(
        view.as_ref()
            .map_or_else(Vec::new, |view| view.rays.iter().map(curve_item).collect()),
    ));
    props.set_details_ticks(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.spectrum_ticks.iter().map(tick_item).collect()
    })));
    props.set_details_summary(view.as_ref().map_or_else(SharedString::new, |view| {
        view.spectrum_summary.as_str().into()
    }));
    props.set_details_colors(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.colors.iter().map(color_pair_item).collect()
    })));
    props.set_details_color_note(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.color_note.as_str().into()),
    );
    props.set_details_rows(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.gem_rows.iter().map(line_item).collect()
    })));
    props.set_details_optics(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.optics_rows.iter().map(line_item).collect()
    })));
    props.set_details_variants(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.variants.iter().map(line_item).collect()
    })));
    props.set_details_source_groups(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.source_groups.iter().map(line_item).collect()
    })));
    props.set_details_care(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.care.as_str().into()),
    );
    props.set_details_sources(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.sources.as_str().into()),
    );
    props.set_details_ri_curves(model(view.as_ref().map_or_else(Vec::new, |view| {
        view.ri_curves.iter().map(curve_item).collect()
    })));
    props.set_details_ri_readout(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.ri_readout.as_str().into()),
    );
    props.set_details_ri_top(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.ri_top.as_str().into()),
    );
    props.set_details_ri_bottom(
        view.as_ref()
            .map_or_else(SharedString::new, |view| view.ri_bottom.as_str().into()),
    );
    DETAILS_KEY.with(|cell| *cell.borrow_mut() = Some(key));
}

/// Builds the rows of the page the tab shows (the material or the color picker, the Material
/// Details), when they are out of date.
pub(super) fn push_pickers(props: &PropsModel, state: &AppState, pushed: &mut Pushed) {
    match props.get_stone_page() {
        1 => {
            let query = props.get_material_query().to_string();
            let key = (
                query,
                state.session.design.material.name.clone(),
                state.props.custom_materials.len(),
            );
            if pushed.materials_key.as_ref() != Some(&key) {
                let items: Vec<MaterialItem> = material_rows(state, &key.0)
                    .iter()
                    .map(material_item)
                    .collect();
                props.set_materials(ModelRc::new(VecModel::from(items)));
                pushed.materials_key = Some(key);
            }
        }
        2 => {
            // The rows come from the design's material and its color, and every one of them
            // works out a spectrum: rebuilt only when either changed (or the page just opened).
            let key = (
                state.session.design.material.clone(),
                state.props.custom_materials.len(),
            );
            if pushed.colors_key.as_ref() != Some(&key) {
                let items: Vec<MaterialItem> = color_rows(state).iter().map(color_item).collect();
                props.set_colors(ModelRc::new(VecModel::from(items)));
                pushed.colors_key = Some(key);
            }
        }
        4 => push_details(props, state),
        _ => {}
    }
}

/// Whether a stored value differs from the one last pushed. Both are copies of the same
/// stored setting, so exact inequality is the change test.
#[expect(
    clippy::float_cmp,
    reason = "change detection between two copies of the same stored value; any bit difference means it moved"
)]
fn moved(old: f32, new: f32) -> bool {
    old != new
}

/// Pushes the Stone tab's values and the page it shows.
pub(super) fn push(props: &PropsModel, state: &AppState, pushed: &mut Pushed) {
    let view = stone_view(state);
    let was = pushed.stone.as_ref();

    props.set_material_name(
        state
            .session
            .design
            .material
            .name
            .clone()
            .unwrap_or_default()
            .into(),
    );
    props.set_material_title(view.material_title.as_str().into());
    props.set_material_detail(view.material_detail.as_str().into());
    props.set_material_family(view.identity.family.as_str().into());
    props.set_material_builtin(view.identity.builtin);
    // The grid chips in card order; the toughness chip is separate (it may take a row of its
    // own, see the card).
    props.set_material_chips(string_model(
        [
            &view.identity.ri,
            &view.identity.critical,
            &view.identity.dispersion,
            &view.identity.specific_gravity,
            &view.identity.mohs,
        ]
        .into_iter()
        .filter(|chip| !chip.is_empty())
        .cloned(),
    ));
    props.set_material_toughness(view.identity.toughness.as_str().into());
    props.set_material_toughness_range(view.identity.toughness_is_range);
    props.set_material_facts(view.identity.cleavage_line.as_str().into());
    props.set_material_cleavage_warn(view.identity.cleavage_warns);
    push_body_swatch(props, state);
    props.set_effective_ri(view.effective_ri_text.as_str().into());
    props.set_color_label(view.color_label.as_str().into());
    props.set_color_enabled(view.color_enabled);
    props.set_width_note(view.width_note.as_str().into());
    props.set_axis_available(view.axis_available);
    props.set_axis_biaxial(view.axis_biaxial);
    props.set_axis_biaxial_text(view.axis_biaxial_text.as_str().into());
    props.set_axis_summary(view.axis_summary.as_str().into());
    props.set_axis_material_default(view.axis_material_default);
    if was.is_none() {
        props.set_color_names(string_model(body_color_names()));
    }

    // The editable fields follow the design only when the design's value moved.
    if was.is_none_or(|old| old.ri_text != view.ri_text) {
        props.set_ri_text(view.ri_text.as_str().into());
    }
    if was.is_none_or(|old| old.width_text != view.width_text) {
        props.set_width_text(view.width_text.as_str().into());
    }
    if was.is_none_or(|old| moved(old.haze_position, view.haze_position)) {
        props.set_haze(view.haze_position);
    }
    if was.is_none_or(|old| old.frosted != view.frosted) {
        props.set_frosted(view.frosted);
    }
    if was.is_none_or(|old| moved(old.edge_rounding, view.edge_rounding)) {
        props.set_rounding(view.edge_rounding);
    }
    if was.is_none_or(|old| old.axis_on != view.axis_on) {
        props.set_axis_on(view.axis_on);
    }
    if was.is_none_or(|old| moved(old.axis_tilt_deg, view.axis_tilt_deg)) {
        props.set_axis_tilt(view.axis_tilt_deg);
    }
    if was.is_none_or(|old| moved(old.axis_azimuth_deg, view.axis_azimuth_deg)) {
        props.set_axis_azimuth(view.axis_azimuth_deg);
    }
    if was.is_none_or(|old| old.axis_second_on != view.axis_second_on) {
        props.set_axis_second_on(view.axis_second_on);
    }
    if was.is_none_or(|old| moved(old.axis_second_deg, view.axis_second_deg)) {
        props.set_axis_second(view.axis_second_deg);
    }
    pushed.stone = Some(view);
    push_axis_presets(props, state, pushed);
    push_pickers(props, state, pushed);
}

/// A cached body swatch: the selection it was worked out for, the custom-material count at that
/// time, and the resulting face-up color (`None` when the color is unknown).
type BodySwatchEntry = (MaterialSelection, usize, Option<[u8; 3]>);

thread_local! {
    /// The design's body-color selection and the swatch worked out for it. The swatch needs the
    /// color picker's list (a spectrum per row), so it is rebuilt only when the selection moves.
    static BODY_SWATCH: RefCell<Option<BodySwatchEntry>> = const { RefCell::new(None) };
}

/// Pushes the face-up color of the design's body color (the material card's swatch and the
/// Body Color row's). Without a known color the swatch is transparent and
/// `body-swatch-known` is false.
fn push_body_swatch(props: &PropsModel, state: &AppState) {
    let selection = &state.session.design.material;
    let customs = state.props.custom_materials.len();
    let rgb = BODY_SWATCH.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((key, count, rgb)) = cache.as_ref()
            && key == selection
            && *count == customs
        {
            return *rgb;
        }
        let rgb = body_color_swatch(state);
        *cache = Some((selection.clone(), customs, rgb));
        rgb
    });
    props.set_body_swatch_known(rgb.is_some());
    props.set_body_swatch(rgb.map_or(Color::from_argb_u8(0, 0, 0, 0), |[r, g, b]| {
        Color::from_rgb_u8(r, g, b)
    }));
}

/// Builds the Crystal Axis preset buttons when the material they depend on changed: the
/// color-named ones are worked out from the material's absorption, so they are not rebuilt on
/// every refresh.
fn push_axis_presets(props: &PropsModel, state: &AppState, pushed: &mut Pushed) {
    let key = (
        state.session.design.material.name.clone(),
        state.props.custom_materials.len(),
    );
    if pushed.axis_presets_key.as_ref() == Some(&key) {
        return;
    }
    props.set_axis_presets(string_model(
        axis_preset_rows(state).into_iter().map(|row| row.label),
    ));
    pushed.axis_presets_key = Some(key);
}

/// Shows page `page` of the tab (0 settings, 1 materials, 2 colors, 3 custom form, 4 Material
/// Details). The sub-pages ask the sheet for its full height.
fn open_page(window: &AppWindow, state: &Shared, page: i32) {
    let props = window.global::<PropsModel>();
    let page = page.clamp(0, 4);
    if page == 4 {
        DETAILS_KEY.with(|cell| *cell.borrow_mut() = None);
    }
    if page == 1 {
        props.set_material_query(SharedString::new());
    }
    if page == 3 {
        props.set_custom_error(SharedString::new());
    }
    if page != 0 {
        window.global::<Shell>().set_sheet_detent(2);
    }
    props.set_stone_page(page);
    with_pushed(|pushed| {
        pushed.materials_key = None;
        pushed.colors_key = None;
        push_pickers(&props, &state.borrow(), pushed);
    });
}

/// The search text changed: rebuild the material rows.
fn material_query_changed(window: &AppWindow, state: &Shared, _query: SharedString) {
    let props = window.global::<PropsModel>();
    with_pushed(|pushed| {
        pushed.materials_key = None;
        push_pickers(&props, &state.borrow(), pushed);
    });
}

/// A material was picked: it becomes the design's material and the picker closes.
#[expect(
    clippy::needless_pass_by_value,
    reason = "bind1 takes fn(&AppWindow, &Shared, A) with the Slint callback payload passed by value"
)]
fn pick_material(window: &AppWindow, state: &Shared, name: SharedString) {
    let result = select_material(&mut state.borrow_mut(), &name);
    if result.is_ok() {
        window.global::<PropsModel>().set_stone_page(0);
    }
    finish(window, state, result);
}

/// A body color was picked: `index` is the row of the picker (`color_rows`), which is worked
/// out again from the design, so it names the same color the list showed.
fn pick_color(window: &AppWindow, state: &Shared, index: i32) {
    let result = set_color_entry(&mut state.borrow_mut(), index);
    if result.is_ok() {
        window.global::<PropsModel>().set_stone_page(0);
    }
    finish(window, state, result);
}

/// An effect slider was released or a switch flipped: apply whichever of the four
/// controls differs from the design.
fn effects_released(window: &AppWindow, state: &Shared) {
    let props = window.global::<PropsModel>();
    let (haze, frosted, rounding) = (props.get_haze(), props.get_frosted(), props.get_rounding());
    let (axis_on, tilt, azimuth) = (
        props.get_axis_on(),
        props.get_axis_tilt(),
        props.get_axis_azimuth(),
    );
    let (second_on, second) = (props.get_axis_second_on(), props.get_axis_second());
    let results = {
        let mut guard = state.borrow_mut();
        let app = &mut *guard;
        let view = stone_view(app);
        let differs = |shown: f32, wanted: f32| (shown - wanted).abs() > SLIDER_EPSILON;
        let mut results = Vec::new();
        if differs(view.haze_position, haze) {
            results.push(set_inclusion_haze(app, haze));
        }
        if view.frosted != frosted {
            results.push(set_frosted_girdle(app, frosted));
        }
        if differs(view.edge_rounding, rounding) {
            results.push(set_edge_rounding(app, rounding));
        }
        if view.axis_on != axis_on
            || differs(view.axis_tilt_deg, tilt)
            || differs(view.axis_azimuth_deg, azimuth)
        {
            results.push(set_crystal_axis(app, axis_on, tilt, azimuth));
        }
        if view.axis_second_on != second_on || (second_on && differs(view.axis_second_deg, second))
        {
            results.push(set_second_axis(app, second_on, second));
        }
        results
    };
    let mut changed = false;
    let mut failure = None;
    for result in results {
        match result {
            Ok(did_change) => changed |= did_change,
            Err(message) => failure = failure.or(Some(message)),
        }
    }
    finish(window, state, failure.map_or(Ok(changed), Err));
}

/// A Crystal Axis preset button was tapped: the preset at `index` of the buttons
/// (`axis_preset_rows`) is applied as one undoable edit.
fn axis_preset_picked(window: &AppWindow, state: &Shared, index: i32) {
    let result = usize::try_from(index).map_or(Ok(false), |index| {
        apply_axis_preset(&mut state.borrow_mut(), index)
    });
    finish(window, state, result);
}

/// "As Material": the design's own Crystal Axis is switched off.
fn axis_as_material(window: &AppWindow, state: &Shared) {
    let result = use_material_axis(&mut state.borrow_mut());
    finish(window, state, result);
}

/// "Save and Use" of the custom-material form.
fn save_custom(window: &AppWindow, state: &Shared) {
    let props = window.global::<PropsModel>();
    let input = CustomMaterialInput {
        name: props.get_custom_name().to_string(),
        ri: props.get_custom_ri().to_string(),
        dispersion: props.get_custom_dispersion().to_string(),
        birefringence: props.get_custom_birefringence().to_string(),
        specific_gravity: props.get_custom_sg().to_string(),
        color_index: props.get_custom_color(),
    };
    let name = input.name.trim().to_owned();
    let result = add_custom_material(&mut state.borrow_mut(), &input);
    match result {
        Err(message) => props.set_custom_error(message.as_str().into()),
        Ok(changed) => {
            props.set_custom_name(SharedString::new());
            props.set_custom_ri(SharedString::new());
            props.set_custom_dispersion(SharedString::new());
            props.set_custom_birefringence(SharedString::new());
            props.set_custom_sg(SharedString::new());
            props.set_custom_color(0);
            props.set_custom_error(SharedString::new());
            props.set_stone_page(0);
            toast::show(window, &format!("{name} is now this design's material."));
            finish(window, state, Ok(changed));
        }
    }
}
