//! Five successive results of one view, for the tests of every host.
//!
//! The desktop, the browser and the phone run the same sequence: a measured zero, a Fire
//! that was not measured, a view without light, a failure and a recovery with another
//! material and head angle. Only the inputs are shared; each host writes the texts it
//! expects by hand, since each formats them its own way.
//!
//! Compiled for tests only (`test-fixtures`).

/// The material of the first four results.
pub const DESIGN_MATERIAL: &str = "Quartz";
/// The material of the recovery.
pub const OTHER_MATERIAL: &str = "Ruby";

/// How a request was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAnswer {
    /// Every figure was measured.
    Figures,
    /// Fire and, with it, Scintillation were not measured.
    FiguresWithoutFire,
    /// The lighting gives white paper no light.
    NoReferenceLight,
    /// There was no usable stone.
    Failure,
}

/// One request and its answer.
///
/// The figures of an answer that does not carry them are placeholders: numbers that no
/// host may show or copy.
#[derive(Debug, Clone, Copy)]
pub struct HostReading {
    /// The request's identity, higher for a later request.
    pub request: u64,
    /// How it was answered.
    pub answer: HostAnswer,
    /// Brilliance, percent.
    pub brilliance_pct: f32,
    /// Fire, percent.
    pub fire_pct: f32,
    /// Scintillation, percent.
    pub scintillation_pct: f32,
    /// Windowing, percent.
    pub windowing_pct: f32,
    /// Extinction, percent.
    pub extinction_pct: f32,
    /// Contrast, 0 to 100.
    pub contrast: f32,
    /// The Red, Green, Blue, Leak and Lost shares of the face, percent.
    pub zones_pct: [f32; 5],
    /// The head shadow of the request, degrees.
    pub head_deg: f32,
    /// The traced material.
    pub material: &'static str,
}

/// A measured result whose Brilliance is a measured zero.
const FIRST: HostReading = HostReading {
    request: 11,
    answer: HostAnswer::Figures,
    brilliance_pct: 0.0,
    fire_pct: 1.5,
    scintillation_pct: 40.0,
    windowing_pct: 5.0,
    extinction_pct: 29.0,
    contrast: 27.0,
    zones_pct: [44.0, 19.0, 16.0, 9.0, 12.0],
    head_deg: 16.0,
    material: DESIGN_MATERIAL,
};

/// An answer without figures.
const fn absent(request: u64, answer: HostAnswer, head_deg: f32) -> HostReading {
    HostReading {
        request,
        answer,
        brilliance_pct: 88.0,
        fire_pct: 8.5,
        scintillation_pct: 77.0,
        windowing_pct: 11.0,
        extinction_pct: 33.0,
        head_deg,
        ..FIRST
    }
}

/// The sequence, in the order the requests are made.
pub const HOST_READINGS: [HostReading; 5] = [
    FIRST,
    HostReading {
        request: 12,
        answer: HostAnswer::FiguresWithoutFire,
        fire_pct: 8.5,
        scintillation_pct: 77.0,
        head_deg: 17.0,
        ..FIRST
    },
    absent(13, HostAnswer::NoReferenceLight, 18.0),
    absent(14, HostAnswer::Failure, 19.0),
    HostReading {
        request: 15,
        answer: HostAnswer::Figures,
        brilliance_pct: 62.0,
        fire_pct: 2.5,
        scintillation_pct: 35.0,
        windowing_pct: 6.0,
        extinction_pct: 18.0,
        contrast: 41.0,
        zones_pct: [50.0, 20.0, 10.0, 8.0, 12.0],
        head_deg: 22.0,
        material: OTHER_MATERIAL,
    },
];
