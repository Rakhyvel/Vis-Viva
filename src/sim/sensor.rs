/// The type of instrument in a sensor
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    IrSpectrometer,
}

impl Instrument {
    pub fn name(&self) -> &'static str {
        match self {
            Instrument::IrSpectrometer => "IR spectrometer",
        }
    }
}

/// A module that measures the body below its craft
pub struct Sensor {
    pub instrument: Instrument,
    pub enabled: bool,
    pub power_watts: f32,
    pub fov_deg: f64,
    pub cadence_s: f64,
}

impl Sensor {
    /// The width of the ground that one sample sees, at `distance` from the center of a body with `radius`
    pub fn footprint_width(&self, distance: f64, radius: f64) -> f64 {
        let half_fov = (self.fov_deg / 2.0).to_radians();
        let sine = distance / radius * half_fov.sin();
        let half_angle = if sine < 1.0 {
            sine.asin() - half_fov
        } else {
            // If the field of view is wider than the body, the sample sees all of the near side
            (radius / distance).acos()
        };
        2.0 * radius * half_angle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor(fov_deg: f64) -> Sensor {
        Sensor {
            instrument: Instrument::IrSpectrometer,
            enabled: true,
            power_watts: 0.0,
            fov_deg,
            cadence_s: 60.0,
        }
    }

    #[test]
    fn in_a_low_orbit_the_ground_is_nearly_flat() {
        let width = sensor(10.0).footprint_width(1.01, 1.0);
        let flat = 2.0 * 0.01 * 5f64.to_radians().tan();
        assert!((width / flat - 1.0).abs() < 1e-3, "{width} vs {flat}");
    }

    #[test]
    fn from_far_away_a_wider_view_sees_no_more_than_the_near_side() {
        let near_side = 2.0 * (1.0 / 16.0f64).acos();
        assert_eq!(sensor(10.0).footprint_width(16.0, 1.0), near_side);
        assert_eq!(sensor(90.0).footprint_width(16.0, 1.0), near_side);
    }
}
