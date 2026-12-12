use crate::{
    astro::{epoch::EphemerisTime, units::SECONDS_PER_DAY},
    sim::{
        geomes::{CrustGeome, Geome, Layer, MantleGeome, SurfaceGeome},
        resources::Resource,
    },
};

impl Resource {
    pub fn long_name(&self) -> &'static str {
        match self {
            Resource::Energy => "Energy",
            Resource::Water => "Water",
            Resource::Oxygen => "Oxygen",
            Resource::Hydrogen => "Hydrogen",
        }
    }

    pub fn short_name(&self) -> &'static str {
        match self {
            Resource::Energy => "E",
            Resource::Water => "H2O",
            Resource::Oxygen => "O2",
            Resource::Hydrogen => "H2",
        }
    }

    pub fn presentation_units(&self) -> (&'static str, &'static str) {
        match self {
            Resource::Energy => ("kWh", "kW"),
            Resource::Water | Resource::Oxygen | Resource::Hydrogen => ("kg", "kg/day"),
        }
    }

    pub fn presentation_scalars(&self) -> (f32, f32) {
        match self {
            Resource::Energy => (1.0 / 3.6e6, 1.0 / 1000.0),
            Resource::Water | Resource::Oxygen | Resource::Hydrogen => {
                (1.0, SECONDS_PER_DAY as f32)
            }
        }
    }
}

/// Format power with its sign, and adjusted to its SI order of magnitude
pub fn power(watts: f32) -> String {
    if watts.abs() < 1000.0 {
        format!("{watts:+.0} W")
    } else {
        format!("{:+.2} kW", watts / 1000.0)
    }
}

/// Format a countdown
pub fn countdown(t: EphemerisTime, now: EphemerisTime) -> String {
    if now >= t {
        "done".into()
    } else {
        format!("T- {}", (t - now).short_duration())
    }
}

impl Layer {
    pub fn name(&self) -> &'static str {
        match self {
            Layer::Surface => "Surface",
            Layer::Crust => "Crust",
            Layer::Mantle => "Mantle",
        }
    }
}

impl Geome {
    pub fn name(&self) -> &'static str {
        match self {
            Geome::Surface(None) => "Bare crust",
            Geome::Surface(Some(SurfaceGeome::WaterIce)) => "Frost",
            Geome::Surface(Some(SurfaceGeome::Regolith)) => "Regolith",
            Geome::Surface(Some(SurfaceGeome::ImpactEjecta)) => "Ejecta",
            Geome::Crust(CrustGeome::Ice) => "Ice",
            Geome::Crust(CrustGeome::Mafic) => "Mafic",
            Geome::Crust(CrustGeome::Anorthositic) => "Anorthositic",
            Geome::Crust(CrustGeome::Basaltic) => "Basaltic",
            Geome::Crust(CrustGeome::Silicate) => "Silicate",
            Geome::Mantle(MantleGeome::Rock) => "Rock",
            Geome::Mantle(MantleGeome::Ocean) => "Ocean",
            Geome::Mantle(MantleGeome::Iron) => "Iron",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_powers_show_in_watts_and_large_ones_in_kilowatts() {
        assert_eq!(power(-15.0), "-15 W");
        assert_eq!(power(5310.0), "+5.31 kW");
    }

    #[test]
    fn a_countdown_says_done_once_its_time_comes() {
        let t = EphemerisTime::epoch() + EphemerisTime::from_days(2.0);
        assert_eq!(countdown(t, EphemerisTime::epoch()), "T- 2d 00h");
        assert_eq!(countdown(t, t), "done");
    }
}
