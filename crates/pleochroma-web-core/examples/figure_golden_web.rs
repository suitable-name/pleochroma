//! Local browser entry points for the figure golden evidence. See `figure_golden.html`.

#[cfg(target_arch = "wasm32")]
mod run {
    use pleochroma_figure_golden::{
        driver::RECORDED,
        evidence::{control_evidence, run_evidence},
        schema::CASE_IDS,
    };
    use serde::Serialize;
    use wasm_bindgen::{JsValue, prelude::wasm_bindgen};

    fn json(value: &impl Serialize) -> Result<String, JsValue> {
        serde_json::to_string(value).map_err(|error| JsValue::from_str(&error.to_string()))
    }

    fn require_browser() -> Result<(), JsValue> {
        if web_sys::window().is_some() {
            Ok(())
        } else {
            Err(JsValue::from_str("The figure golden browser reader requires a browser window."))
        }
    }

    /// The six reviewed ids, for choosing a separate negative control.
    #[wasm_bindgen]
    pub fn figure_golden_cases() -> Result<String, JsValue> {
        require_browser()?;
        json(&CASE_IDS)
    }

    /// Runs all measured cases and returns the complete evidence, including any differences.
    #[wasm_bindgen]
    pub fn figure_golden_evidence() -> Result<String, JsValue> {
        require_browser()?;
        let report = run_evidence(RECORDED).map_err(|error| JsValue::from_str(&error))?;
        json(&report)
    }

    /// Runs one fixture's deliberate comparator failure independently of the measured cases.
    #[wasm_bindgen]
    pub fn figure_golden_control(id: &str) -> Result<String, JsValue> {
        require_browser()?;
        let report = control_evidence(RECORDED, id).map_err(|error| JsValue::from_str(&error))?;
        json(&report)
    }
}
