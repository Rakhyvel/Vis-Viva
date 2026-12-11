/// The type of instrument in a sensor
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    IrSpectrometer,
}

/// A module that measures the body below its craft
pub struct Sensor {
    pub instrument: Instrument,
    pub enabled: bool,
    pub power_watts: f32,
    pub fov_deg: f64,
    pub cadence_s: f64,
}
